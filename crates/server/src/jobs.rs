//! Scheduled jobs (`crons/`). Only the orphaned file cleanup is ported; metrics sampling
//! and rollup are deferred (`docs/PLAN.md`, "Deferred product work").

use crate::{db::now_millis, files, state::AppState};
use std::{
    path::{Component, Path},
    time::Duration,
};

/// `ORPHAN_GRACE_MS`: a file this new may still be on its way into a message
const ORPHAN_GRACE_MS: i64 = 15 * 60 * 1000;
/// `ORPHAN_BATCH_SIZE`
const ORPHAN_BATCH_SIZE: i64 = 500;
/// `*/15 * * * *`
const CLEANUP_EVERY_MS: i64 = 15 * 60 * 1000;

/// `loadCrons`: the cleanup runs at start, then on every quarter hour
pub fn start(state: AppState) {
    let tasks = state.tasks.clone();
    let uploads = state.clone();
    tasks.spawn(async move {
        // The first tick runs at startup. A later tick catches files whose
        // deadline was still in the future when this process started.
        let mut tick = tokio::time::interval(files::TEMP_FILE_TTL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = uploads.shutdown.cancelled() => return,
                _ = tick.tick() => {
                    let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
                    if let Err(error) = files::cleanup_temporary_files(&uploads.paths.tmp, &uploads.temp_files, now).await {
                        tracing::warn!("temporary upload scan failed: {error}");
                    }
                }
            }
        }
    });
    tasks.spawn(async move {
        while !state.shutdown.is_cancelled() {
            if let Err(error) = cleanup_files(&state).await {
                tracing::error!("file cleanup: {error}");
            }
            let now = now_millis();
            let next = (now / CLEANUP_EVERY_MS + 1) * CLEANUP_EVERY_MS;
            loop {
                if let Err(error) = cleanup_account_files(&state.pool, &state.paths.public).await {
                    tracing::error!("account file cleanup: {error}");
                }
                let delay = Duration::from_millis(next.saturating_sub(now_millis()).max(0) as u64);
                tokio::select! {
                    biased;
                    _ = state.shutdown.cancelled() => return,
                    _ = tokio::time::sleep(delay) => break,
                    _ = state.account_file_cleanup.notified() => {}
                }
            }
        }
    });
}

/// Keep failed removals queued for retry. Names remain reserved until the disk copy is gone.
pub(crate) async fn cleanup_account_files(
    pool: &sqlx::SqlitePool,
    public: &Path,
) -> Result<(), sqlx::Error> {
    let mut after = String::new();
    loop {
        let names: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM account_file_deletions WHERE name > ? ORDER BY name LIMIT ?",
        )
        .bind(&after)
        .bind(ORPHAN_BATCH_SIZE)
        .fetch_all(pool)
        .await?;
        if names.is_empty() {
            return Ok(());
        }
        for name in names {
            after = name;
            if !matches!(Path::new(&after).components().next(), Some(Component::Normal(part)) if part == after.as_str())
            {
                tracing::error!("invalid stored name in account file cleanup");
                continue;
            }
            if let Err(error) = tokio::fs::remove_file(public.join(&after)).await
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::error!("could not remove an account file: {error}");
                continue;
            }
            sqlx::query("DELETE FROM account_file_deletions WHERE name = ?")
                .bind(&after)
                .execute(pool)
                .await?;
        }
    }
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
