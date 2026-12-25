//! The tRPC v11 WebSocket server, wire-compatible with `@trpc/server/adapters/ws` as the
//! reference server configures it (no transformer, default error shape, keep-alive
//! 30 s ping / 10 s pong):
//!
//! - with `?connectionParams=1` the first frame is `{"method":"connectionParams","data"}`
//!   and the context (the token's user) is created from it; without, from no params. A
//!   failed context answers `{"id":null,"error"}` and closes the socket. The error's data
//!   has `stage: "startup"` and a `reason`, which are ours and not in the reference
//! - `{"id","method":"query"|"mutation","params":{"path","input"}}` is answered with
//!   `{"id","result":{"type":"data","data"}}` or `{"id","error"}`
//! - a subscription answers `started`, then `data` per event, until
//!   `{"id","method":"subscription.stop"}` or the socket closes; it never sends `stopped`
//!   on its own, like a pubsub observable
//! - `PING` is answered with `PONG`; the server sends `PING` after 30 s of silence and
//!   closes the socket when nothing arrives within 10 s

mod accounts;
mod channel_admin;
mod emojis;
mod error;
mod file_routes;
mod invites;
mod procedures;
pub(crate) mod profile;
mod roles;
mod routes;
mod server_admin;
mod soundboard;
mod validation;
mod voice;

pub use error::TrpcError;
pub(crate) use procedures::{parse_setting, update_settings_row};

use crate::{queries, state::AppState};
use axum::extract::ws::{Message, Utf8Bytes, WebSocket};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc},
    task::AbortHandle,
};

const KEEP_ALIVE_PING: Duration = Duration::from_secs(30);
const KEEP_ALIVE_PONG_WAIT: Duration = Duration::from_secs(10);
const SIGN_IN_DEADLINE: Duration = Duration::from_secs(60);
const REQUEST_DEADLINE: Duration = Duration::from_secs(30);
const VOICE_REQUEST_DEADLINE: Duration = Duration::from_secs(60);
const MAX_REQUESTS: usize = 32;
const MAX_SUBSCRIPTIONS: usize = 128;
const MAX_OUTGOING_MESSAGES: usize = 256;
const MAX_OUTGOING_BYTES: usize = 8 * 1024 * 1024;
const OUTGOING_GRACE: Duration = Duration::from_secs(5);

/// how long a refused client gets to read why
const REFUSAL_WAIT: Duration = Duration::from_secs(2);

static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub(crate) struct Outgoing {
    sender: mpsc::Sender<QueuedMessage>,
    bytes: Arc<Semaphore>,
    overload: Arc<Overload>,
}

pub(crate) struct QueuedMessage {
    message: Message,
    // Include the frame being written in the byte budget until the sink releases it.
    _bytes: OwnedSemaphorePermit,
}

#[derive(Default)]
struct Overload {
    full: AtomicBool,
    ready: Notify,
}

impl Outgoing {
    pub(crate) fn channel() -> (Self, mpsc::Receiver<QueuedMessage>) {
        let (sender, receiver) = mpsc::channel(MAX_OUTGOING_MESSAGES);
        (
            Self {
                sender,
                bytes: Arc::new(Semaphore::new(MAX_OUTGOING_BYTES)),
                overload: Arc::new(Overload::default()),
            },
            receiver,
        )
    }

    pub(crate) fn send(&self, message: Message) -> Result<(), ()> {
        if self.sender.is_closed() || self.is_overloaded() {
            return Err(());
        }
        let Some(size) = Self::frame_size(&message) else {
            return self.overflow("bytes");
        };
        let Ok(bytes) = self.bytes.clone().try_acquire_many_owned(size) else {
            return self.overflow("bytes");
        };
        match self.sender.try_send(QueuedMessage {
            message,
            _bytes: bytes,
        }) {
            Ok(()) => Ok(()),
            Err(mpsc::error::TrySendError::Closed(_)) => Err(()),
            Err(mpsc::error::TrySendError::Full(_)) => self.overflow("messages"),
        }
    }

    async fn send_wait(&self, message: Message) -> Result<(), ()> {
        if self.sender.is_closed() || self.is_overloaded() {
            return Err(());
        }
        let Some(size) = Self::frame_size(&message) else {
            return self.overflow("bytes");
        };
        let enqueue = async {
            let bytes = self
                .bytes
                .clone()
                .acquire_many_owned(size)
                .await
                .map_err(|_| ())?;
            if self.is_overloaded() {
                return Err(());
            }
            self.sender
                .send(QueuedMessage {
                    message,
                    _bytes: bytes,
                })
                .await
                .map_err(|_| ())
        };
        match tokio::time::timeout(OUTGOING_GRACE, enqueue).await {
            Ok(result) => result,
            Err(_) => self.overflow("backpressure"),
        }
    }

    fn frame_size(message: &Message) -> Option<u32> {
        let payload = match message {
            Message::Text(text) => text.len(),
            Message::Binary(bytes) | Message::Ping(bytes) | Message::Pong(bytes) => bytes.len(),
            Message::Close(frame) => frame.as_ref().map_or(0, |frame| frame.reason.len() + 2),
        };
        let size = payload.saturating_add(16);
        (size <= MAX_OUTGOING_BYTES).then_some(size as u32)
    }

    fn is_overloaded(&self) -> bool {
        self.overload.full.load(Ordering::Acquire)
    }

    fn overflow(&self, limit: &'static str) -> Result<(), ()> {
        if !self.overload.full.swap(true, Ordering::AcqRel) {
            tracing::warn!(
                limit,
                "WebSocket outgoing queue full; closing slow connection"
            );
            self.overload.ready.notify_one();
        }
        Err(())
    }
}

/// what the reference keeps on its tRPC context and on the socket
pub struct Session {
    pub id: u64,
    pub state: AppState,
    pub user: queries::User,
    /// Client IP from the socket or a configured proxy chain, plus the socket port.
    pub address: SocketAddr,
    pub user_agent: Option<String>,
    pub mutable: Mutex<SessionState>,
    outgoing: Outgoing,
}

#[derive(Default)]
pub struct SessionState {
    /// set by `others.joinServer`; protected procedures need it
    pub authenticated: bool,
    pub handshake_hash: String,
    pub closed: bool,
    voice_move_channel: Option<i64>,
}

impl Session {
    pub fn voice_channel(&self) -> Option<i64> {
        self.state.presence.voice_channel(self.user.id, self.id)
    }

    pub fn set_voice_membership(&self, channel_id: Option<i64>, moved: bool, attempt: Option<u64>) {
        self.mutable.lock().unwrap().voice_move_channel = channel_id.filter(|_| moved);
        if let Some((previous, attempt)) =
            self.state
                .presence
                .mark_voice_session(self.user.id, self.id, channel_id, attempt)
        {
            self.state.pubsub.publish_for_connection(
                previous,
                crate::state::events::VOICE_TAKEN_OVER,
                json!({ "attempt": attempt }),
            );
        }
    }

    pub fn has_voice_move_access(&self, channel_id: i64) -> bool {
        self.mutable.lock().unwrap().voice_move_channel == Some(channel_id)
            && self.voice_channel() == Some(channel_id)
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    async fn send(&self, value: Value) {
        let _ = self
            .outgoing
            .send_wait(Message::Text(Utf8Bytes::from(value.to_string())))
            .await;
    }

    pub async fn credentials_current(&self) -> Result<bool, sqlx::Error> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT 1 FROM users WHERE id = ? AND banned = 0 AND token_version = ?",
        )
        .bind(self.user.id)
        .bind(self.user.token_version)
        .fetch_optional(&self.state.pool)
        .await?
        .is_some())
    }

    pub fn is_authenticated(&self) -> bool {
        let connection = self.mutable.lock().unwrap();
        !connection.closed
            && connection.authenticated
            && self.state.presence.is_active(self.user.id, self.id)
    }
}

#[derive(Deserialize)]
struct Request {
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Params>,
    #[serde(default)]
    data: Option<Value>,
}

#[derive(Deserialize)]
struct Params {
    path: String,
    #[serde(default)]
    input: Option<Value>,
}

pub async fn serve(
    state: AppState,
    socket: WebSocket,
    address: SocketAddr,
    user_agent: Option<String>,
    expects_params: bool,
) {
    let (mut sink, mut stream) = socket.split();
    let (outgoing, mut queue) = Outgoing::channel();
    let overload = outgoing.overload.clone();
    let shutdown = state.shutdown.clone();

    let mut writer = tokio::spawn(async move {
        let drain = async {
            while let Some(QueuedMessage { message, _bytes }) = queue.recv().await {
                let close = matches!(message, Message::Close(_));
                if sink.send(message).await.is_err() || close {
                    break;
                }
            }
        };
        let (code, reason) = tokio::select! {
            biased;
            _ = shutdown.cancelled() => (1001, "Server shutting down."),
            _ = overload.ready.notified() => (1013, "Outgoing queue full. Reconnect to reload."),
            _ = drain => return,
        };
        queue.close();
        drop(queue);
        let frame = Message::Close(Some(axum::extract::ws::CloseFrame {
            code,
            reason: reason.into(),
        }));
        let _ = tokio::time::timeout(REFUSAL_WAIT, sink.send(frame)).await;
    });

    let reject = |outgoing: &Outgoing, error: TrpcError| {
        let _ = outgoing.send(Message::Text(Utf8Bytes::from(
            json!({ "id": null, "error": error.shape(None) }).to_string(),
        )));
        let _ = outgoing.send(Message::Close(None));
    };

    // the context, from the first frame when params are expected
    let user = if expects_params {
        let sign_in_attempt = async {
            let text = next_text(&mut stream).await?;
            Some(match read_token(&text) {
                Ok(token) => sign_in(&state, &token).await,
                Err(error) => Err(error),
            })
        };
        let login = tokio::select! {
            _ = &mut writer => return,
            result = tokio::time::timeout(SIGN_IN_DEADLINE, sign_in_attempt) => result,
        };
        match login {
            Ok(Some(result)) => result,
            Ok(None) => {
                writer.abort();
                return;
            }
            Err(_) => Err(
                TrpcError::new("TIMEOUT", "Login timed out. Please refresh.")
                    .because("startup", "login_timeout"),
            ),
        }
    } else {
        Err(missing_token())
    };

    let user = match user {
        Ok(user) => user,
        Err(error) => {
            tracing::info!(cause = ?error.cause, "connection refused");
            reject(&outgoing, error);
            if tokio::time::timeout(REFUSAL_WAIT, &mut writer)
                .await
                .is_err()
            {
                writer.abort();
                return;
            }
            // closing with the client's first requests still unread would reset the
            // connection, and the client could lose the answer
            let _ = tokio::time::timeout(REFUSAL_WAIT, async {
                while let Some(Ok(_)) = stream.next().await {}
            })
            .await;
            return;
        }
    };

    let session = Arc::new(Session {
        id: NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed),
        state,
        user,
        address,
        user_agent,
        mutable: Mutex::new(SessionState::default()),
        outgoing: outgoing.clone(),
    });
    let mut subscriptions: HashMap<String, AbortHandle> = HashMap::new();
    let request_slots = Arc::new(Semaphore::new(MAX_REQUESTS));
    let mut awaiting_pong = false;

    loop {
        let wait = if awaiting_pong {
            KEEP_ALIVE_PONG_WAIT
        } else {
            KEEP_ALIVE_PING
        };

        let next = tokio::select! {
            biased;
            _ = &mut writer => break,
            next = tokio::time::timeout(wait, stream.next()) => next,
        };
        let message = match next {
            Ok(Some(Ok(message))) => message,
            Ok(_) => break,
            Err(_) if awaiting_pong => break,
            Err(_) => {
                awaiting_pong = true;
                let _ = outgoing
                    .send_wait(Message::Text(Utf8Bytes::from_static("PING")))
                    .await;
                continue;
            }
        };

        awaiting_pong = false;

        let text = match message {
            Message::Text(text) => text.to_string(),
            Message::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Message::Close(_) => break,
            _ => continue,
        };

        match text.as_str() {
            "PING" => {
                let _ = outgoing
                    .send_wait(Message::Text(Utf8Bytes::from_static("PONG")))
                    .await;
                continue;
            }
            "PONG" => continue,
            _ => {}
        }

        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            session
                .send(json!({
                    "id": null,
                    "error": TrpcError::new("PARSE_ERROR", "Unable to parse message").shape(None),
                }))
                .await;
            continue;
        };

        // a batch is an array of requests
        let requests = match value {
            Value::Array(items) => items,
            other => vec![other],
        };

        for request in requests {
            if outgoing.is_overloaded() {
                break;
            }
            handle(&session, request, &mut subscriptions, &request_slots).await;
        }

        subscriptions.retain(|_, handle| !handle.is_finished());
    }

    for (_, handle) in subscriptions {
        handle.abort();
    }

    writer.abort();
    on_close(&session).await;
}

fn missing_token() -> TrpcError {
    TrpcError::new("UNAUTHORIZED", "Invalid authentication token")
        .because("startup", "credentials_missing")
}

/// the token in the connection params frame
fn read_token(text: &str) -> Result<String, TrpcError> {
    let malformed = || {
        TrpcError::new("BAD_REQUEST", "Invalid connection params")
            .because("startup", "malformed_params")
    };
    let request = serde_json::from_str::<Request>(text).map_err(|_| malformed())?;

    if request.method != "connectionParams" {
        return Err(malformed());
    }

    match request.data {
        None | Some(Value::Null) => Err(missing_token()),
        Some(Value::Object(data)) => match data.get("token") {
            None | Some(Value::Null) => Err(missing_token()),
            Some(Value::String(token)) if token.is_empty() => Err(missing_token()),
            Some(Value::String(token)) => Ok(token.clone()),
            Some(_) => Err(malformed()),
        },
        Some(_) => Err(malformed()),
    }
}

/// a database failure says nothing about the token, so it is not reported as a refusal
async fn sign_in(state: &AppState, token: &str) -> Result<queries::User, TrpcError> {
    match queries::get_user_by_token(state, token).await {
        Ok(Some(user)) => Ok(user),
        Ok(None) => Err(
            TrpcError::new("UNAUTHORIZED", "Invalid authentication token")
                .because("startup", "credentials_rejected"),
        ),
        Err(error) => Err(TrpcError::internal(error).because("startup", "backend_failure")),
    }
}

async fn next_text(stream: &mut futures::stream::SplitStream<WebSocket>) -> Option<String> {
    while let Some(Ok(message)) = stream.next().await {
        match message {
            Message::Text(text) => return Some(text.to_string()),
            Message::Close(_) => return None,
            _ => {}
        }
    }

    None
}

fn id_key(id: &Value) -> String {
    id.to_string()
}

async fn handle(
    session: &Arc<Session>,
    request: Value,
    subscriptions: &mut HashMap<String, AbortHandle>,
    request_slots: &Arc<Semaphore>,
) {
    let Ok(request) = serde_json::from_value::<Request>(request) else {
        session
            .send(json!({
                "id": null,
                "error": TrpcError::new("PARSE_ERROR", "Invalid request").shape(None),
            }))
            .await;
        return;
    };

    let Some(id) = request.id.clone().filter(|id| !id.is_null()) else {
        session
            .send(json!({
                "id": null,
                "error": TrpcError::new("PARSE_ERROR", "`id` is required").shape(None),
            }))
            .await;
        return;
    };

    if request.method == "subscription.stop" {
        if let Some(handle) = subscriptions.remove(&id_key(&id)) {
            handle.abort();
        }
        return;
    }

    let Some(params) = request.params else {
        session
            .send(json!({
                "id": id,
                "error": TrpcError::new("PARSE_ERROR", "Invalid request").shape(None),
            }))
            .await;
        return;
    };

    match request.method.as_str() {
        "query" | "mutation" => {
            let Ok(slot) = request_slots.clone().try_acquire_owned() else {
                reject_busy(session, id, &params.path, "request").await;
                return;
            };
            let session = session.clone();
            let tasks = session.state.tasks.clone();
            tasks.spawn(async move {
                let _slot = slot;
                let result = run_request(&session, &request.method, &params.path, params.input, &id).await;
                let Some(result) = result else {
                    return;
                };
                let response = match result {
                    Ok(Some(data)) => json!({ "id": id, "result": { "type": "data", "data": data } }),
                    Ok(None) => json!({ "id": id, "result": { "type": "data" } }),
                    Err(error) => {
                        error.log(&params.path);
                        json!({ "id": id, "error": error.shape(Some(&params.path)) })
                    }
                };
                session.send(response).await;
            });
        }
        "subscription" => {
            subscriptions.retain(|_, handle| !handle.is_finished());
            let key = id_key(&id);
            if subscriptions.contains_key(&key) {
                session.send(json!({
                    "id": id,
                    "error": TrpcError::new("BAD_REQUEST", &format!("Duplicate id {id}")).shape(Some(&params.path)),
                })).await;
                return;
            }
            if subscriptions.len() >= MAX_SUBSCRIPTIONS {
                reject_busy(session, id, &params.path, "subscription").await;
                return;
            }

            let task = {
                let session = session.clone();
                let id = id.clone();
                tokio::spawn(async move {
                    let path = params.path;

                    match routes::subscribe(&session, &path, params.input) {
                        Ok(mut events) => {
                            session.send(json!({ "id": id, "result": { "type": "started" } })).await;

                            while let Some(data) = events.next().await {
                                session.send(json!({ "id": id, "result": { "type": "data", "data": data } })).await;
                            }
                        }
                        Err(error) => {
                            error.log(&path);
                            session.send(json!({ "id": id, "error": error.shape(Some(&path)) })).await;
                        }
                    }
                })
            };

            subscriptions.insert(key, task.abort_handle());
        }
        _ => session.send(json!({
            "id": id,
            "error": TrpcError::new("METHOD_NOT_SUPPORTED", "Unsupported method").shape(Some(&params.path)),
        })).await,
    }
}

async fn reject_busy(session: &Session, id: Value, path: &str, limit: &'static str) {
    tracing::warn!(
        connection = session.id,
        limit,
        "WebSocket work limit reached"
    );
    let error = TrpcError::new(
        "TOO_MANY_REQUESTS",
        "Connection is busy. Try again shortly.",
    );
    session
        .send(json!({ "id": id, "error": error.shape(Some(path)) }))
        .await;
}

async fn run_request(
    session: &Arc<Session>,
    method: &str,
    path: &str,
    input: Option<Value>,
    id: &Value,
) -> Option<Result<Option<Value>, TrpcError>> {
    let deadline = if path.starts_with("voice.") || path == "others.joinServer" {
        VOICE_REQUEST_DEADLINE
    } else {
        REQUEST_DEADLINE
    };
    let mut work = std::pin::pin!(routes::call(session, method, path, input));
    match tokio::time::timeout(deadline, work.as_mut()).await {
        Ok(result) => Some(result),
        Err(_) => {
            tracing::warn!(connection = session.id, path, "WebSocket request timed out");
            let mut message = "Request timed out.";
            let may_write = method == "mutation" || path == "others.joinServer";
            if may_write {
                message = "Request timed out. Check whether it completed before retrying.";
            }
            let error = TrpcError::new("TIMEOUT", message);
            session
                .send(json!({ "id": id, "error": error.shape(Some(path)) }))
                .await;

            // Writes may have committed part of a file or database operation already.
            // Let them finish with their admission slot held and send only one reply.
            if may_write && let Err(error) = work.await {
                error.log(path);
            }
            None
        }
    }
}

/// `handleSocketClose`: the user goes offline with their last connection
async fn on_close(session: &Session) {
    let authenticated = {
        let mut connection = session.mutable.lock().unwrap();
        connection.closed = true;
        connection.authenticated
    };
    let _voice = session.state.presence.lock_voice(session.user.id).await;
    let (last, voice_channel) = session.state.presence.remove(session.user.id, session.id);
    if !authenticated {
        return;
    }

    // `handleSocketClose`: the call goes with the last connection, or with the one that
    // joined it
    if let Some(runtime) = session.state.voice.runtime_of_user(session.user.id)
        && voice_channel == Some(runtime.id)
    {
        voice::remove_user_from_voice(&session.state, &runtime, session.user.id).await;
    }

    if last {
        session
            .state
            .pubsub
            .publish(crate::state::events::USER_LEAVE, json!(session.user.id));
        session.state.activity.forget_user_ip(session.user.id);
        tracing::info!("{} left the server", session.user.name);
        session.state.activity.log(
            "USER_LEFT",
            Some(session.user.id),
            crate::activity_log::empty(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn outgoing_message_limit_marks_the_connection_overloaded() {
        let (outgoing, mut queue) = Outgoing::channel();
        for _ in 0..MAX_OUTGOING_MESSAGES {
            assert!(outgoing.send(Message::Text("ping".into())).is_ok());
        }
        assert!(outgoing.send(Message::Text("overflow".into())).is_err());
        outgoing.overload.ready.notified().await;
        assert!(outgoing.is_overloaded());

        queue.try_recv().unwrap();
        assert!(outgoing.send(Message::Text("still closed".into())).is_err());
    }

    #[tokio::test]
    async fn temporarily_full_queue_can_recover_without_disconnect() {
        let (outgoing, mut queue) = Outgoing::channel();
        for _ in 0..MAX_OUTGOING_MESSAGES {
            assert!(outgoing.send(Message::Text("queued".into())).is_ok());
        }
        let mut waiting = std::pin::pin!(outgoing.send_wait(Message::Text("reply".into())));
        assert!(futures::poll!(&mut waiting).is_pending());
        assert!(!outgoing.is_overloaded());
        queue.try_recv().unwrap();
        assert!(waiting.await.is_ok());
        assert!(!outgoing.is_overloaded());
    }

    #[tokio::test]
    async fn sustained_queue_pressure_requests_a_disconnect() {
        let (outgoing, _queue) = Outgoing::channel();
        for _ in 0..MAX_OUTGOING_MESSAGES {
            assert!(outgoing.send(Message::Text("queued".into())).is_ok());
        }
        assert!(
            outgoing
                .send_wait(Message::Text("stalled".into()))
                .await
                .is_err()
        );
        assert!(outgoing.is_overloaded());
        // The writer can observe this even while a socket send is stalled.
        assert!(futures::poll!(std::pin::pin!(outgoing.overload.ready.notified())).is_ready());
    }

    #[test]
    fn outgoing_byte_budget_counts_the_frame_being_written() {
        let half = vec![0; MAX_OUTGOING_BYTES / 2 - 16];
        let (outgoing, mut queue) = Outgoing::channel();
        assert!(outgoing.send(Message::Binary(half.clone().into())).is_ok());
        let writing = queue.try_recv().unwrap();
        assert!(outgoing.send(Message::Binary(half.into())).is_ok());
        assert_eq!(outgoing.bytes.available_permits(), 0);
        drop(writing);
        assert_eq!(outgoing.bytes.available_permits(), MAX_OUTGOING_BYTES / 2);
        assert!(outgoing.send(Message::Text("fits again".into())).is_ok());

        assert!(
            outgoing
                .send(Message::Binary(vec![0; MAX_OUTGOING_BYTES / 2].into()))
                .is_err()
        );
        assert!(outgoing.is_overloaded());
    }

    #[test]
    fn closed_writer_does_not_report_queue_overload() {
        let (outgoing, queue) = Outgoing::channel();
        drop(queue);
        assert!(outgoing.send(Message::Text("reply".into())).is_err());
        assert!(!outgoing.is_overloaded());
    }

    fn reason(text: &str) -> &'static str {
        read_token(text).unwrap_err().cause.unwrap().1
    }

    #[test]
    fn reads_the_token_or_says_what_is_wrong() {
        let params = |data: &str| format!(r#"{{"method":"connectionParams","data":{data}}}"#);

        assert_eq!(read_token(&params(r#"{"token":"t"}"#)).unwrap(), "t");

        for data in ["null", "{}", r#"{"token":null}"#, r#"{"token":""}"#] {
            assert_eq!(reason(&params(data)), "credentials_missing", "{data}");
        }

        for data in [r#"{"token":1}"#, "[]", r#""t""#] {
            assert_eq!(reason(&params(data)), "malformed_params", "{data}");
        }

        assert_eq!(reason("not json"), "malformed_params");
        assert_eq!(
            reason(r#"{"id":1,"method":"query","params":{"path":"others.handshake"}}"#),
            "malformed_params"
        );
    }

    #[test]
    fn the_cause_is_sent_with_the_error() {
        let shape = missing_token().shape(None);

        assert_eq!(shape["data"]["stage"], "startup");
        assert_eq!(shape["data"]["reason"], "credentials_missing");
    }
}
