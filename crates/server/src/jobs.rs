//! Scheduled jobs (`crons/`). Only the orphaned file cleanup is ported; metrics sampling
//! and rollup are deferred (see `docs/PLAN.md`, S4.D).

use crate::{db::now_millis, files, state::AppState};
use std::time::Duration;

/// `ORPHAN_GRACE_MS`: a file this new may still be on its way into a message
const ORPHAN_GRACE_MS: i64 = 15 * 60 * 1000;
/// `ORPHAN_BATCH_SIZE`
const ORPHAN_BATCH_SIZE: i64 = 500;
/// `*/15 * * * *`
const CLEANUP_EVERY_MS: i64 = 15 * 60 * 1000;

/// `loadCrons`: the cleanup runs at start, then on every quarter hour
pub fn start(state: AppState) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = cleanup_files(&state).await {
                tracing::error!("file cleanup: {error}");
            }
            let now = now_millis();
            let next = (now / CLEANUP_EVERY_MS + 1) * CLEANUP_EVERY_MS;
            tokio::time::sleep(Duration::from_millis((next - now) as u64)).await;
        }
    });
}

/// `cleanupFiles`: files no message, avatar, banner, emoji, reaction or logo uses
async fn cleanup_files(state: &AppState) -> Result<(), sqlx::Error> {
    // `getOrphanedFileIds`
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT f.id FROM files f
         WHERE f.created_at < ?
         AND NOT EXISTS (SELECT 1 FROM message_files mf WHERE mf.file_id = f.id)
         AND NOT EXISTS (SELECT 1 FROM users u WHERE u.avatar_id = f.id OR u.banner_id = f.id)
         AND NOT EXISTS (SELECT 1 FROM emojis e WHERE e.file_id = f.id)
         AND NOT EXISTS (SELECT 1 FROM message_reactions mr WHERE mr.file_id = f.id)
         AND NOT EXISTS (SELECT 1 FROM settings s WHERE s.logo_id = f.id)
         LIMIT ?",
    )
    .bind(now_millis() - ORPHAN_GRACE_MS)
    .bind(ORPHAN_BATCH_SIZE)
    .fetch_all(&state.pool)
    .await?;

    if ids.is_empty() {
        tracing::debug!("[Cron] No orphaned files found.");
        return Ok(());
    }

    tracing::info!("[Cron] Found {} orphaned files. Cleaning up...", ids.len());
    for id in &ids {
        files::remove_file(state, *id).await?;
    }
    tracing::info!("[Cron] Cleaned up {} orphaned files.", ids.len());
    Ok(())
}
