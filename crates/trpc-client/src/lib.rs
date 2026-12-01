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
        let state = self.state.lock().unwrap();

        state.closed.as_ref().map(|info| Error::Closed {
            code: info.code,
            reason: info.reason.clone(),
        })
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

        if let Some(error) = self.inner.closed_error() {
            return Err(error);
        }

        self.inner.state.lock().unwrap().subscriptions.insert(
            id,
            SubscriptionSender {
                events: tx,
                started: Some(started_tx),
            },
        );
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

        if let Some(error) = self.inner.closed_error() {
            return Err(error);
        }

        self.inner.state.lock().unwrap().calls.insert(id, tx);
        self.inner.send(protocol::request(id, method, path, input));

        let value = match rx.await {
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
