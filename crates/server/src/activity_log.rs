//! The activity log (`queues/activity-log`): what administrators and members did, written
//! off the request path by one task. Nothing reads it yet; it is kept as the reference
//! keeps it so the same data volume serves both servers.
//!
//! Detail objects follow `TActivityLogDetailsMap` (`packages/shared/src/logs.ts`). Fields
//! the reference leaves `undefined` are left out, as `JSON.stringify` drops them.

use serde_json::{Map, Value};
use sqlx::SqlitePool;
use std::{collections::HashMap, sync::Mutex};
use tokio::sync::mpsc;

/// entries waiting to be written. A full queue drops the entry with a warning rather than
/// holding up the request that caused it
const QUEUE_CAPACITY: usize = 4096;

struct Entry {
    kind: &'static str,
    user_id: Option<i64>,
    details: Value,
    ip: Option<String>,
    created_at: i64,
}

pub struct ActivityLog {
    sender: mpsc::Sender<Option<Entry>>,
    /// `usersIpMap`: each joined user's address, set on join and cleared when their last
    /// connection closes
    ips: Mutex<HashMap<i64, String>>,
}

impl ActivityLog {
    /// starts the writer; must run inside the Tokio runtime
    pub fn start(pool: SqlitePool) -> Self {
        let (sender, mut receiver) = mpsc::channel::<Option<Entry>>(QUEUE_CAPACITY);

        tokio::spawn(async move {
            while let Some(Some(entry)) = receiver.recv().await {
                let details = entry.details.to_string();
                let result = sqlx::query(
                    "INSERT INTO activity_log (user_id, type, details, ip, created_at) VALUES (?, ?, ?, ?, ?)",
                )
                .bind(entry.user_id)
                .bind(entry.kind)
                .bind(details)
                .bind(entry.ip)
                .bind(entry.created_at)
                .execute(&pool)
                .await;

                // as the reference, a failed write (such as `USER_DELETED`, whose user row
                // is already gone) is reported and skipped
                if let Err(error) = result {
                    tracing::error!("activity log {}: {error}", entry.kind);
                }
            }
        });

        Self {
            sender,
            ips: Mutex::default(),
        }
    }

    /// Called once after the last session and worker have finished logging.
    pub async fn shutdown(&self) {
        let _ = self.sender.send(None).await;
        self.sender.closed().await;
    }

    pub fn save_user_ip(&self, user_id: i64, ip: String) {
        self.ips.lock().unwrap().insert(user_id, ip);
    }

    pub fn forget_user_ip(&self, user_id: i64) {
        self.ips.lock().unwrap().remove(&user_id);
    }

    /// `enqueueActivityLog` with the user's saved address
    pub fn log(&self, kind: &'static str, user_id: Option<i64>, details: Value) {
        self.log_with_ip(kind, user_id, details, None);
    }

    /// `enqueueActivityLog` with an explicit address, falling back to the user's saved one
    pub fn log_with_ip(
        &self,
        kind: &'static str,
        user_id: Option<i64>,
        details: Value,
        ip: Option<String>,
    ) {
        let ip = ip
            .filter(|ip| !ip.is_empty())
            .or_else(|| user_id.and_then(|id| self.ips.lock().unwrap().get(&id).cloned()));
        let entry = Entry {
            kind,
            user_id,
            details,
            ip,
            created_at: crate::db::now_millis(),
        };

        if self.sender.try_send(Some(entry)).is_err() {
            tracing::warn!("activity log queue full, dropped {kind}");
        }
    }
}

/// an object without the keys whose value the reference leaves `undefined`
pub fn details(pairs: impl IntoIterator<Item = (&'static str, Option<Value>)>) -> Value {
    Value::Object(
        pairs
            .into_iter()
            .filter_map(|(key, value)| value.map(|value| (key.to_owned(), value)))
            .collect::<Map<_, _>>(),
    )
}

pub fn empty() -> Value {
    Value::Object(Map::new())
}
