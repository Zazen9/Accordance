//! Server administration procedures from `routers/others`: `getSettings`,
//! `getStorageSettings`, `updateServer` and `useSecretToken`.

use super::{Session, TrpcError, error::invariant, validation};
use crate::{
    auth,
    db::now_millis,
    permissions, publishers,
    queries::OWNER_ROLE_ID,
    settings,
    state::{AppState, events},
};
use serde_json::{Map, Value, json};
use sqlx::Row;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, TrpcError>;

/// `others.getSettings`: the joined settings row without `secretToken` (the ownership
/// credential and signing key). The join password stays, so the admin form can show it
pub async fn get_settings(session: &Session) -> Result<Value> {
    let state = &session.state;
    permissions::needs_permission(&state.pool, session.user.id, "MANAGE_SETTINGS").await?;
    let mut settings = settings::get(state).await?;
    settings.remove("secretToken");
    Ok(Value::Object(settings))
}

const STORAGE_KEYS: [&str; 19] = [
    "storageUploadEnabled",
    "storageFileSharingInDirectMessages",
    "storageQuota",
    "storageUploadMaxFileSize",
    "storageMaxAvatarSize",
    "storageMaxBannerSize",
    "storageMaxFilesPerMessage",
    "storageSpaceQuotaByUser",
    "storageOverflowAction",
    "storageSignedUrlsEnabled",
    "storageSignedUrlsTtlSeconds",
    "storageSignedUrlsIncludeAssets",
    "storageImageOptimizationEnabled",
    "storageImageOptimizationQuality",
    "storageMediaProxyEnabled",
    "storageMediaProxyMaxSize",
    "storageMediaProxyTimeoutSeconds",
    "storageMediaProxyCacheSeconds",
    "storageMediaProxyMaxRedirects",
];

/// `others.getStorageSettings`: the storage settings, disk usage and per-plugin usage
pub async fn get_storage_settings(session: &Session) -> Result<Value> {
    let state = &session.state;
    permissions::needs_permission(&state.pool, session.user.id, "MANAGE_STORAGE").await?;

    let settings = settings::get(state).await?;
    let storage_settings: Map<String, Value> = STORAGE_KEYS
        .iter()
        .map(|key| {
            let value = settings.get(*key).cloned().unwrap_or(Value::Null);
            ((*key).to_owned(), value)
        })
        .collect();

    Ok(json!({
        "storageSettings": storage_settings,
        "diskMetrics": disk_metrics(state).await?,
        "pluginStorage": plugin_storage(state).await?,
    }))
}

/// `others.updateServer`: the reference updates its own binary only in a production
/// build outside Docker and otherwise does nothing. This server is shipped as a Docker
/// image (and standalone binaries without a self-updater yet), so it never updates itself
pub async fn update_server(session: &Session) -> Result<()> {
    permissions::needs_permission(&session.state.pool, session.user.id, "MANAGE_UPDATES").await
}

/// `others.useSecretToken`: claiming the server's owner role with the first-run token,
/// whose SHA-256 is stored in `settings.secret_token`
pub async fn use_secret_token(session: &Session, input: Option<Value>) -> Result<Value> {
    let object = input
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| validation::invalid_type("object", input.as_ref(), json!([])))?;
    let token = object.get("token");
    let token = token
        .and_then(Value::as_str)
        .ok_or_else(|| validation::invalid_type("string", token, json!(["token"])))?;

    let state = &session.state;
    let settings = settings::get(state).await?;
    let stored = settings.get("secretToken").and_then(Value::as_str);
    invariant(
        stored.is_some_and(|stored| auth::safe_compare(&auth::sha256_hex(token), stored)),
        "FORBIDDEN",
        "Invalid secret token",
    )?;

    let user_id = session.user.id;
    let already_owner: Option<i64> = sqlx::query_scalar(
        "SELECT user_id FROM user_roles WHERE user_id = ? AND role_id = ? LIMIT 1",
    )
    .bind(user_id)
    .bind(OWNER_ROLE_ID)
    .fetch_optional(&state.pool)
    .await?;
    invariant(
        already_owner.is_none(),
        "CONFLICT",
        "You already have the owner role.",
    )?;

    sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (?, ?, ?)")
        .bind(user_id)
        .bind(OWNER_ROLE_ID)
        .bind(now_millis())
        .execute(&state.pool)
        .await?;

    // as the reference: only the user update, no channel list change for the new owner
    publishers::publish_user(state, user_id, events::USER_UPDATE).await?;
    state.activity.log(
        "USER_CLAIMED_OWNERSHIP",
        Some(user_id),
        crate::activity_log::empty(),
    );

    let completed = settings
        .get("serverWizardCompleted")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok(json!({ "showServerWizard": !completed }))
}

/// `getUsedFileQuota`: the size of every stored file
async fn used_file_quota(state: &AppState) -> Result<i64> {
    let used: Option<i64> = sqlx::query_scalar("SELECT SUM(size) FROM files")
        .fetch_one(&state.pool)
        .await?;
    Ok(used.unwrap_or(0))
}

/// `getDiskMetrics` (`utils/metrics.ts`). The reference lists file systems through
/// systeminformation (`df -lkPTx squashfs`, keeping device-backed lines) and picks the
/// longest mount containing the data path, or else the first one listed. The same rule
/// runs here over `/proc/self/mounts`, with `statvfs` sizes in whole KiB as `df -k` gives
async fn disk_metrics(state: &AppState) -> Result<Value> {
    let (total, used) = disk_usage(&state.paths.data).unwrap_or((0, 0));
    Ok(json!({
        "totalSpace": total,
        "usedSpace": used,
        "freeSpace": total - used,
        "accordanceUsedSpace": used_file_quota(state).await?,
    }))
}

fn disk_usage(data: &Path) -> Option<(i64, i64)> {
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mount = disk_mount(&mounts, data).unwrap_or_else(|| data.to_path_buf());
    let stat = rustix::fs::statvfs(&mount).ok()?;
    let fragment = stat.f_frsize.max(1);
    let kib = |blocks: u64| -> i64 { (blocks.saturating_mul(fragment) / 1024 * 1024) as i64 };
    Some((
        kib(stat.f_blocks),
        kib(stat.f_blocks.saturating_sub(stat.f_bfree)),
    ))
}

/// the mount `getDiskForDataPath` would choose from a mount table
fn disk_mount(mounts: &str, data: &Path) -> Option<PathBuf> {
    let disks: Vec<PathBuf> = mounts
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(' ');
            let source = fields.next()?;
            let target = fields.next()?;
            let kind = fields.next()?;
            (source.starts_with('/') && kind != "squashfs").then(|| PathBuf::from(unescape(target)))
        })
        .collect();

    disks
        .iter()
        .filter(|mount| data.starts_with(mount))
        .max_by_key(|mount| mount.as_os_str().len())
        .or_else(|| disks.first())
        .cloned()
}

/// mount table paths escape space, tab, newline and backslash as octal (`\040`)
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && let Some(code) = std::str::from_utf8(&bytes[i + 1..i + 4])
                .ok()
                .and_then(|digits| u8::from_str_radix(digits, 8).ok())
        {
            out.push(code);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `getStorageUsageByPlugin` (`db/queries/files.ts`)
async fn plugin_storage(state: &AppState) -> Result<Value> {
    let rows = sqlx::query(
        "SELECT f.plugin_id AS plugin_id, COUNT(*) AS file_count,
                COALESCE(SUM(f.size), 0) AS used_space,
                EXISTS (SELECT 1 FROM plugin_data pd WHERE pd.plugin_id = f.plugin_id) AS installed
         FROM files f
         WHERE f.plugin_id IS NOT NULL
         GROUP BY f.plugin_id
         ORDER BY used_space DESC",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Value::Array(
        rows.iter()
            .map(|row| {
                json!({
                    "pluginId": row.get::<String, _>("plugin_id"),
                    "fileCount": row.get::<i64, _>("file_count"),
                    "usedSpace": row.get::<i64, _>("used_space"),
                    "installed": row.get::<i64, _>("installed") != 0,
                })
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTS: &str = "proc /proc proc rw 0 0
overlay / overlay rw 0 0
/dev/nvme0n1p2 /home btrfs rw 0 0
tmpfs /tmp tmpfs rw 0 0
/dev/loop0 /snap/core squashfs ro 0 0
/dev/sdb1 /home/bun/.config/my\\040data ext4 rw 0 0
/dev/sdc1 /home/bun/.config btrfs rw 0 0
";

    #[test]
    fn picks_the_longest_device_mount_containing_the_data_path() {
        let pick = |path: &str| disk_mount(MOUNTS, Path::new(path)).unwrap();
        assert_eq!(
            pick("/home/bun/.config/accordance"),
            Path::new("/home/bun/.config")
        );
        assert_eq!(
            pick("/home/bun/.config/my data/x"),
            Path::new("/home/bun/.config/my data")
        );
        assert_eq!(pick("/home/bruce/data"), Path::new("/home"));
        // tmpfs, overlay and squashfs are not listed: the first device mount is used
        assert_eq!(pick("/tmp/data"), Path::new("/home"));
        assert_eq!(pick("/snap/core/data"), Path::new("/home"));
        assert_eq!(
            disk_mount("overlay / overlay rw 0 0", Path::new("/data")),
            None
        );
    }
}
