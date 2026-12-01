//! What every request shares: the database, the configuration, the server's signing
//! secret, who is online, and the event bus behind tRPC subscriptions.

use crate::config::Config;
use serde_json::Value;
use sqlx::SqlitePool;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub pool: SqlitePool,
    pub config: Config,
    /// `settings.secret_token`: signs sign-in tokens and file links; never changes
    pub secret: String,
    pub presence: Presence,
    pub pubsub: PubSub,
}

impl std::ops::Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl AppState {
    pub async fn new(pool: SqlitePool, config: Config) -> Result<Self, String> {
        let secret: Option<String> =
            sqlx::query_scalar("SELECT secret_token FROM settings LIMIT 1")
                .fetch_one(&pool)
                .await
                .map_err(|error| format!("server settings: {error}"))?;

        Ok(Self(Arc::new(Inner {
            pool,
            config,
            secret: secret.ok_or("secret token not found in the server settings")?,
            presence: Presence::default(),
            pubsub: PubSub::new(),
        })))
    }
}

/// signed-in WebSocket connections per user (`userSockets` in `utils/wss.ts`); a user is
/// online while they have at least one
#[derive(Default)]
pub struct Presence {
    sockets: Mutex<HashMap<i64, HashSet<u64>>>,
}

impl Presence {
    pub fn add(&self, user_id: i64, connection: u64) {
        self.sockets
            .lock()
            .unwrap()
            .entry(user_id)
            .or_default()
            .insert(connection);
    }

    /// true when that was the user's last connection
    pub fn remove(&self, user_id: i64, connection: u64) -> bool {
        let mut sockets = self.sockets.lock().unwrap();

        let Some(set) = sockets.get_mut(&user_id) else {
            return false;
        };

        set.remove(&connection);

        if set.is_empty() {
            sockets.remove(&user_id);
            return true;
        }

        false
    }

    pub fn is_online(&self, user_id: i64) -> bool {
        self.sockets.lock().unwrap().contains_key(&user_id)
    }
}

/// one published event: to every `subscribe` listener of the topic, or (with `targets`)
/// only to those users' `subscribe_for` listeners, as `utils/pubsub.ts`
#[derive(Debug)]
pub struct Event {
    pub topic: &'static str,
    pub targets: Option<Vec<i64>>,
    pub payload: Value,
}

pub struct PubSub {
    sender: broadcast::Sender<Arc<Event>>,
}

impl PubSub {
    fn new() -> Self {
        // a slow subscriber skips ahead rather than holding memory for everyone
        let (sender, _) = broadcast::channel(1024);
        Self { sender }
    }

    pub fn publish(&self, topic: &'static str, payload: Value) {
        let _ = self.sender.send(Arc::new(Event {
            topic,
            targets: None,
            payload,
        }));
    }

    #[allow(dead_code)]
    pub fn publish_for(&self, user_ids: Vec<i64>, topic: &'static str, payload: Value) {
        let _ = self.sender.send(Arc::new(Event {
            topic,
            targets: Some(user_ids),
            payload,
        }));
    }

    pub fn receiver(&self) -> broadcast::Receiver<Arc<Event>> {
        self.sender.subscribe()
    }
}

/// `ServerEvents` in `packages/shared/src/events.ts`
pub mod events {
    pub const USER_JOIN: &str = "userJoin";
    pub const USER_LEAVE: &str = "userLeave";
    pub const USER_CREATE: &str = "userCreate";
}
