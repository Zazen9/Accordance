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
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{sync::mpsc, task::AbortHandle};

const KEEP_ALIVE_PING: Duration = Duration::from_secs(30);
const KEEP_ALIVE_PONG_WAIT: Duration = Duration::from_secs(10);
const SIGN_IN_DEADLINE: Duration = Duration::from_secs(60);
/// how long a refused client gets to read why
const REFUSAL_WAIT: Duration = Duration::from_secs(2);

static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);

/// what the reference keeps on its tRPC context and on the socket
pub struct Session {
    pub id: u64,
    pub state: AppState,
    pub user: queries::User,
    /// Client IP from the socket or a configured proxy chain, plus the socket port.
    pub address: SocketAddr,
    pub user_agent: Option<String>,
    pub mutable: Mutex<SessionState>,
    outgoing: mpsc::UnboundedSender<Message>,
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

    pub fn set_voice_channel(&self, channel_id: Option<i64>) {
        self.set_voice_membership(channel_id, false);
    }

    pub fn set_voice_membership(&self, channel_id: Option<i64>, moved: bool) {
        self.mutable.lock().unwrap().voice_move_channel = channel_id.filter(|_| moved);
        self.state
            .presence
            .mark_voice_session(self.user.id, self.id, channel_id);
    }

    pub fn has_voice_move_access(&self, channel_id: i64) -> bool {
        self.mutable.lock().unwrap().voice_move_channel == Some(channel_id)
            && self.voice_channel() == Some(channel_id)
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    fn send(&self, value: Value) {
        let _ = self
            .outgoing
            .send(Message::Text(Utf8Bytes::from(value.to_string())));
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
        self.mutable.lock().unwrap().authenticated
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
    let (outgoing, mut queue) = mpsc::unbounded_channel::<Message>();

    let mut writer = tokio::spawn(async move {
        while let Some(message) = queue.recv().await {
            let close = matches!(message, Message::Close(_));

            if sink.send(message).await.is_err() || close {
                break;
            }
        }
    });

    let reject = |outgoing: &mpsc::UnboundedSender<Message>, error: TrpcError| {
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
        match tokio::time::timeout(SIGN_IN_DEADLINE, sign_in_attempt).await {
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
                let _ = outgoing.send(Message::Text(Utf8Bytes::from_static("PING")));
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
                let _ = outgoing.send(Message::Text(Utf8Bytes::from_static("PONG")));
                continue;
            }
            "PONG" => continue,
            _ => {}
        }

        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            session.send(json!({
                "id": null,
                "error": TrpcError::new("PARSE_ERROR", "Unable to parse message").shape(None),
            }));
            continue;
        };

        // a batch is an array of requests
        let requests = match value {
            Value::Array(items) => items,
            other => vec![other],
        };

        for request in requests {
            handle(&session, request, &mut subscriptions);
        }

        subscriptions.retain(|_, handle| !handle.is_finished());
    }

    for (_, handle) in subscriptions {
        handle.abort();
    }

    on_close(&session).await;
    drop(session);
    drop(outgoing);
    writer.abort();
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

fn handle(
    session: &Arc<Session>,
    request: Value,
    subscriptions: &mut HashMap<String, AbortHandle>,
) {
    let Ok(request) = serde_json::from_value::<Request>(request) else {
        session.send(json!({
            "id": null,
            "error": TrpcError::new("PARSE_ERROR", "Invalid request").shape(None),
        }));
        return;
    };

    let Some(id) = request.id.clone().filter(|id| !id.is_null()) else {
        session.send(json!({
            "id": null,
            "error": TrpcError::new("PARSE_ERROR", "`id` is required").shape(None),
        }));
        return;
    };

    if request.method == "subscription.stop" {
        if let Some(handle) = subscriptions.remove(&id_key(&id)) {
            handle.abort();
        }
        return;
    }

    let Some(params) = request.params else {
        session.send(json!({
            "id": id,
            "error": TrpcError::new("PARSE_ERROR", "Invalid request").shape(None),
        }));
        return;
    };

    match request.method.as_str() {
        "query" | "mutation" => {
            let session = session.clone();
            tokio::spawn(async move {
                let response = match routes::call(&session, &request.method, &params.path, params.input).await {
                    Ok(Some(data)) => json!({ "id": id, "result": { "type": "data", "data": data } }),
                    Ok(None) => json!({ "id": id, "result": { "type": "data" } }),
                    Err(error) => {
                        error.log(&params.path);
                        json!({ "id": id, "error": error.shape(Some(&params.path)) })
                    }
                };
                session.send(response);
            });
        }
        "subscription" => {
            if subscriptions.contains_key(&id_key(&id)) {
                session.send(json!({
                    "id": id,
                    "error": TrpcError::new("BAD_REQUEST", &format!("Duplicate id {id}")).shape(Some(&params.path)),
                }));
                return;
            }

            let task = {
                let session = session.clone();
                let id = id.clone();
                tokio::spawn(async move {
                    let path = params.path;

                    match routes::subscribe(&session, &path, params.input) {
                        Ok(mut events) => {
                            session.send(json!({ "id": id, "result": { "type": "started" } }));

                            while let Some(data) = events.next().await {
                                session.send(json!({ "id": id, "result": { "type": "data", "data": data } }));
                            }
                        }
                        Err(error) => {
                            error.log(&path);
                            session.send(json!({ "id": id, "error": error.shape(Some(&path)) }));
                        }
                    }
                })
            };

            subscriptions.insert(id_key(&id), task.abort_handle());
        }
        _ => session.send(json!({
            "id": id,
            "error": TrpcError::new("METHOD_NOT_SUPPORTED", "Unsupported method").shape(Some(&params.path)),
        })),
    }
}

/// `handleSocketClose`: the user goes offline with their last connection
async fn on_close(session: &Session) {
    let authenticated = {
        let mut connection = session.mutable.lock().unwrap();
        connection.closed = true;
        connection.authenticated
    };
    let (last, voice_channel) = session.state.presence.remove(session.user.id, session.id);
    if !authenticated {
        return;
    }

    // `handleSocketClose`: the call goes with the last connection, or with the one that
    // joined it
    if let Some(runtime) = session.state.voice.runtime_of_user(session.user.id)
        && (last || voice_channel == Some(runtime.id))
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
