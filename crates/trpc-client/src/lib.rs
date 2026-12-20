//! A minimal tRPC v11 client over WebSocket, enough to talk to the Accordance server:
//! connection params, queries, mutations and subscriptions, plus keep-alive.
//!
//! The same code runs natively (tokio) and in the browser (wasm32). See [`protocol`] for
//! the wire format.

mod protocol;
mod transport;

pub use protocol::ErrorShape;

use futures::{
    FutureExt, Stream, StreamExt,
    channel::{mpsc, oneshot},
    future::Shared,
};
use protocol::{Method, Response, ResultKind};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::HashMap,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use transport::Incoming;

/// matches the web client, which pings every 30 seconds
const KEEP_ALIVE_EVERY: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not connect: {0}")]
    Connect(String),
    #[error("{}", .0.message)]
    Server(ErrorShape),
    /// the server refused the connection itself, before any request
    #[error("{}", .0.message)]
    Startup(ErrorShape),
    #[error("connection closed ({code}{})", if reason.is_empty() { String::new() } else { format!(": {reason}") })]
    Closed { code: u16, reason: String },
    #[error("unexpected response: {0}")]
    Decode(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseInfo {
    pub code: u16,
    pub reason: String,
}

type Reply = Result<Value, Error>;

struct SubscriptionSender {
    events: mpsc::UnboundedSender<Reply>,
    started: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
struct State {
    calls: HashMap<u64, oneshot::Sender<Reply>>,
    subscriptions: HashMap<u64, SubscriptionSender>,
    closed: Option<CloseInfo>,
    /// why the server refused the connection; wins over the close that follows
    refused: Option<ErrorShape>,
}

impl State {
    /// why nothing more can be sent
    fn ended(&self) -> Option<Error> {
        if let Some(error) = &self.refused {
            return Some(Error::Startup(error.clone()));
        }

        self.closed.as_ref().map(|info| Error::Closed {
            code: info.code,
            reason: info.reason.clone(),
        })
    }
}

struct Inner {
    next_id: AtomicU64,
    outgoing: mpsc::UnboundedSender<String>,
    state: Mutex<State>,
    closed: Shared<oneshot::Receiver<CloseInfo>>,
}

impl Inner {
    fn send(&self, text: String) {
        // a send after the socket ended is answered by the close handling below
        let _ = self.outgoing.unbounded_send(text);
    }

    fn closed_error(&self) -> Option<Error> {
        self.state.lock().unwrap().ended()
    }
}

#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

impl Client {
    /// opens `url` (`ws://host:port` or `wss://...`) and sends `params` as the tRPC
    /// connection params, which is how the Accordance server receives the login token
    pub async fn connect(url: &str, params: impl Serialize) -> Result<Self, Error> {
        let params = serde_json::to_value(params)?;
        let separator = if url.contains('?') { '&' } else { '?' };
        let url = format!("{url}{separator}connectionParams=1");

        let transport::Socket { outgoing, incoming } =
            transport::open(&url).await.map_err(Error::Connect)?;

        let (closed_tx, closed_rx) = oneshot::channel();
        let inner = Arc::new(Inner {
            next_id: AtomicU64::new(1),
            outgoing,
            state: Mutex::new(State::default()),
            closed: closed_rx.shared(),
        });

        inner.send(protocol::connection_params(&params));

        transport::spawn(route(Arc::downgrade(&inner), incoming, closed_tx));
        transport::spawn(keep_alive(Arc::downgrade(&inner)));

        Ok(Self { inner })
    }

    pub async fn query<O: DeserializeOwned>(
        &self,
        path: &str,
        input: Option<impl Serialize>,
    ) -> Result<O, Error> {
        self.call(Method::Query, path, input).await
    }

    pub async fn mutation<O: DeserializeOwned>(
        &self,
        path: &str,
        input: Option<impl Serialize>,
    ) -> Result<O, Error> {
        self.call(Method::Mutation, path, input).await
    }

    /// each item is one `data` event; the stream ends when the server stops the
    /// subscription or the connection closes. dropping it stops the subscription
    pub fn subscribe(
        &self,
        path: &str,
        input: Option<impl Serialize>,
    ) -> Result<Subscription, Error> {
        let input = input.map(serde_json::to_value).transpose()?;
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::unbounded();
        let (started_tx, started) = oneshot::channel();

        {
            // checked and added under one lock, so a close in between cannot miss it
            let mut state = self.inner.state.lock().unwrap();

            if let Some(error) = state.ended() {
                return Err(error);
            }

            state.subscriptions.insert(
                id,
                SubscriptionSender {
                    events: tx,
                    started: Some(started_tx),
                },
            );
        }

        self.inner
            .send(protocol::request(id, Method::Subscription, path, input));

        Ok(Subscription {
            id,
            rx,
            started: started.shared(),
            inner: Arc::downgrade(&self.inner),
            ended: false,
        })
    }

    /// resolves once the connection has closed, with the code the server closed it with
    /// (Accordance uses its own codes for kicks and bans)
    pub async fn closed(&self) -> CloseInfo {
        self.inner.closed.clone().await.unwrap_or(CloseInfo {
            code: 1006,
            reason: String::new(),
        })
    }

    async fn call<O: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        input: Option<impl Serialize>,
    ) -> Result<O, Error> {
        let input = input.map(serde_json::to_value).transpose()?;
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();

        {
            let mut state = self.inner.state.lock().unwrap();

            if let Some(error) = state.ended() {
                return Err(error);
            }

            state.calls.insert(id, tx);
        }

        self.inner.send(protocol::request(id, method, path, input));

        // A timed-out or cancelled request may never get a reply. Release its slot
        // on cancellation, even if the connection stays open.
        let mut pending = PendingCall {
            inner: Some(&self.inner),
            id,
        };
        let reply = rx.await;
        pending.inner = None;
        let value = match reply {
            Ok(reply) => reply?,
            Err(_) => {
                return Err(self.inner.closed_error().unwrap_or(Error::Closed {
                    code: 1006,
                    reason: String::new(),
                }));
            }
        };

        Ok(serde_json::from_value(value)?)
    }
}

struct PendingCall<'a> {
    inner: Option<&'a Inner>,
    id: u64,
}

impl Drop for PendingCall<'_> {
    fn drop(&mut self) {
        if let Some(inner) = self.inner {
            inner.state.lock().unwrap().calls.remove(&self.id);
        }
    }
}

pub struct Subscription {
    id: u64,
    rx: mpsc::UnboundedReceiver<Reply>,
    started: Shared<oneshot::Receiver<()>>,
    inner: std::sync::Weak<Inner>,
    ended: bool,
}

impl Subscription {
    /// Wait for the server to register the subscription before fetching its initial state.
    pub async fn wait_started(&self) -> bool {
        self.started.clone().await.is_ok()
    }

    /// the next event decoded as `T`, or `None` once the subscription has ended
    pub async fn next_as<T: DeserializeOwned>(&mut self) -> Option<Result<T, Error>> {
        let item = self.next().await?;

        Some(item.and_then(|value| Ok(serde_json::from_value(value)?)))
    }
}

impl Stream for Subscription {
    type Item = Reply;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let poll = self.rx.poll_next_unpin(cx);

        if let Poll::Ready(None) = poll {
            self.ended = true;
        }

        poll
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if self.ended {
            return;
        }

        if let Some(inner) = self.inner.upgrade() {
            inner.state.lock().unwrap().subscriptions.remove(&self.id);
            inner.send(protocol::subscription_stop(self.id));
        }
    }
}

async fn route(
    inner: std::sync::Weak<Inner>,
    mut incoming: mpsc::UnboundedReceiver<Incoming>,
    closed_tx: oneshot::Sender<CloseInfo>,
) {
    let mut close_info = CloseInfo {
        code: 1006,
        reason: String::new(),
    };

    while let Some(message) = incoming.next().await {
        let Some(inner) = inner.upgrade() else {
            return;
        };

        match message {
            Incoming::Text(text) if text == protocol::PING => inner.send(protocol::PONG.into()),
            Incoming::Text(text) if text == protocol::PONG => {}
            Incoming::Text(text) => dispatch(&inner, &text),
            Incoming::Closed { code, reason } => {
                close_info = CloseInfo { code, reason };
                break;
            }
        }
    }

    if let Some(inner) = inner.upgrade() {
        let mut state = inner.state.lock().unwrap();

        state.closed = Some(close_info.clone());

        // dropping the senders fails every pending call and ends every subscription
        state.calls.clear();
        state.subscriptions.clear();
    }

    let _ = closed_tx.send(close_info);
}

fn dispatch(inner: &Inner, text: &str) {
    let response = match protocol::parse_response(text) {
        Ok(response) => response,
        Err(error) => {
            tracing::warn!(%error, "ignoring a message that is not a tRPC response");
            return;
        }
    };

    let mut state = inner.state.lock().unwrap();

    match response {
        Response::Result { id, kind } => match kind {
            ResultKind::Started => {
                if let Some(started) = state
                    .subscriptions
                    .get_mut(&id)
                    .and_then(|sub| sub.started.take())
                {
                    let _ = started.send(());
                }
            }
            ResultKind::Data(value) => {
                if let Some(tx) = state.calls.remove(&id) {
                    let _ = tx.send(Ok(value));
                } else if let Some(sub) = state.subscriptions.get(&id) {
                    let _ = sub.events.unbounded_send(Ok(value));
                }
            }
            ResultKind::Stopped => {
                state.subscriptions.remove(&id);
            }
        },
        Response::Error {
            id: Some(id),
            error,
        } => {
            if let Some(tx) = state.calls.remove(&id) {
                let _ = tx.send(Err(Error::Server(error)));
            } else if let Some(sub) = state.subscriptions.remove(&id) {
                let _ = sub.events.unbounded_send(Err(Error::Server(error)));
            }
        }
        Response::Error { id: None, error } if error.stage() == Some("startup") => {
            // dropping the senders fails every waiting call with this error
            state.refused = Some(error);
            state.calls.clear();
            state.subscriptions.clear();
        }
        Response::Error { id: None, error } => {
            tracing::warn!(message = %error.message, "server error without a request id");
        }
    }
}

async fn keep_alive(inner: std::sync::Weak<Inner>) {
    let mut ticks = std::pin::pin!(transport::interval_ticks(KEEP_ALIVE_EVERY));

    while ticks.next().await.is_some() {
        let Some(inner) = inner.upgrade() else {
            return;
        };

        if inner.closed_error().is_some() {
            return;
        }

        inner.send(protocol::PING.into());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use futures::SinkExt;
    use serde_json::json;
    use tokio_tungstenite::tungstenite::Message;

    const REFUSED: &str = r#"{"id":null,"error":{"message":"no","code":-32001,"data":{"code":"UNAUTHORIZED","stage":"startup","reason":"credentials_rejected"}}}"#;
    const UNRELATED: &str =
        r#"{"id":null,"error":{"message":"bad","code":-32700,"data":{"code":"PARSE_ERROR"}}}"#;

    /// connects to a server that sends `frames` after the client's first `reads` frames,
    /// then closes
    async fn connect(reads: usize, frames: Vec<&'static str>) -> Client {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());

        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();

            for _ in 0..reads {
                socket.next().await;
            }
            for frame in frames {
                socket.send(Message::text(frame)).await.unwrap();
            }
            let _ = socket.close(None).await;
            while let Some(Ok(_)) = socket.next().await {}
        });

        Client::connect(&url, json!({ "token": "t" }))
            .await
            .unwrap()
    }

    async fn call(client: &Client) -> Result<Value, Error> {
        client.query("others.handshake", None::<()>).await
    }

    fn is_refusal(result: Result<Value, Error>) -> bool {
        matches!(result, Err(Error::Startup(error)) if error.reason() == Some("credentials_rejected"))
    }

    #[tokio::test]
    async fn cancelling_a_call_releases_its_reply_slot() {
        let client = connect(4, vec![]).await;
        {
            let mut request = std::pin::pin!(call(&client));
            assert!(futures::poll!(&mut request).is_pending());
            assert_eq!(client.inner.state.lock().unwrap().calls.len(), 1);
        }
        assert!(client.inner.state.lock().unwrap().calls.is_empty());
    }

    #[tokio::test]
    async fn a_refusal_reaches_a_waiting_call() {
        let client = connect(2, vec![REFUSED]).await;

        assert!(is_refusal(call(&client).await));
    }

    #[tokio::test]
    async fn a_refusal_before_the_first_call_is_kept() {
        let client = connect(1, vec![REFUSED]).await;

        client.closed().await;
        assert!(is_refusal(call(&client).await));
        assert!(matches!(
            client.subscribe("x", None::<()>),
            Err(Error::Startup(_))
        ));
    }

    #[tokio::test]
    async fn other_errors_without_an_id_and_a_lost_socket_are_not_refusals() {
        for frames in [vec![UNRELATED], vec![]] {
            let client = connect(2, frames).await;

            assert!(matches!(call(&client).await, Err(Error::Closed { .. })));
        }

        let answer = r#"{"id":1,"result":{"type":"data","data":7}}"#;
        let client = connect(2, vec![UNRELATED, answer]).await;
        assert_eq!(call(&client).await.unwrap(), json!(7));
    }

    #[tokio::test]
    async fn an_error_with_an_id_stays_with_its_call() {
        let denied =
            r#"{"id":1,"error":{"message":"no","code":-32003,"data":{"code":"FORBIDDEN"}}}"#;
        let client = connect(2, vec![denied]).await;

        assert!(matches!(call(&client).await, Err(Error::Server(_))));
    }
}
