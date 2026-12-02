//! First-run data, as the reference server's `db/seed.ts`: settings, two categories,
//! four channels, the Owner and Member roles, the system user and a welcome message.
//! Runs only when `settings` is empty.

use crate::auth::sha256_hex;
use sqlx::SqlitePool;

/// `Permission` in `packages/shared`, all granted to the Owner role
pub const ALL_PERMISSIONS: &[&str] = &[
    "SEND_MESSAGES",
    "REACT_TO_MESSAGES",
    "PIN_MESSAGES",
    "UPLOAD_FILES",
    "SET_PROFILE_IMAGE",
    "JOIN_VOICE_CHANNELS",
    "SHARE_SCREEN",
    "ENABLE_WEBCAM",
    "SEND_VOICE_REACTION",
    "MANAGE_CHANNELS",
    "MANAGE_CHANNEL_PERMISSIONS",
    "MANAGE_CATEGORIES",
    "MANAGE_ROLES",
    "MANAGE_EMOJIS",
    "MANAGE_SETTINGS",
    "MANAGE_USERS",
    "MOVE_MEMBERS",
    "MANAGE_MESSAGES",
    "MANAGE_STORAGE",
    "MANAGE_INVITES",
    "MANAGE_UPDATES",
    "MANAGE_PLUGINS",
    "MANAGE_PLUGIN_PERMISSIONS",
    "USE_PLUGINS",
    "VIEW_USER_SENSITIVE_DATA",
    "VIEW_METRICS",
];

/// `DEFAULT_ROLE_PERMISSIONS`, for the Member role
const DEFAULT_ROLE_PERMISSIONS: &[&str] = &[
    "JOIN_VOICE_CHANNELS",
    "SEND_MESSAGES",
    "UPLOAD_FILES",
    "SET_PROFILE_IMAGE",
    "SHARE_SCREEN",
    "ENABLE_WEBCAM",
    "SEND_VOICE_REACTION",
];

pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub async fn run(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM settings")
        .fetch_one(pool)
        .await?;

    if count > 0 {
        return Ok(());
    }

    let first_start = now_millis();
    let original_token = uuid::Uuid::now_v7().to_string();
    let signing_secret = crate::auth::generate_signing_secret();
    let mut tx = pool.begin().await?;

    // storage defaults from `packages/shared/src/statics/storage.ts`
    sqlx::query(
        "INSERT INTO settings (
            name, description, password, only_ask_for_password_on_first_join, server_id,
            secret_token, allow_new_users, direct_messages_enabled, storage_uploads_enabled,
            storage_quota, storage_upload_max_file_size, storage_max_avatar_size,
            storage_max_banner_size, storage_max_files_per_message,
            storage_file_sharing_in_direct_messages, storage_space_quota_by_user,
            storage_overflow_action, enable_plugins, enable_search, enable_link_previews,
            metrics_enabled, web_rtc_simulcast_enabled, show_welcome_dialog,
            storage_signed_urls_enabled, storage_signed_urls_ttl_seconds,
            storage_image_optimization_enabled, storage_image_optimization_quality,
            storage_media_proxy_enabled, storage_media_proxy_max_size,
            storage_media_proxy_timeout_seconds, storage_media_proxy_cache_seconds,
            storage_media_proxy_max_redirects
        ) VALUES (?, ?, '', 0, ?, ?, 1, 1, 1, ?, ?, ?, ?, 10, 1, 0, 'prevent', 0, 1, 1, 1, 0, 1,
                  0, 3600, 0, 80, 1, ?, 10, 86400, 3)",
    )
    .bind("Accordance")
    .bind("This is the default Accordance server description. Change me in the server settings!")
    .bind(uuid::Uuid::now_v7().to_string())
    .bind(signing_secret)
    .bind(100_i64 * 1024 * 1024 * 1024)
    .bind(2_i64 * 1024 * 1024 * 1024)
    .bind(3_i64 * 1024 * 1024)
    .bind(3_i64 * 1024 * 1024)
    .bind(100_i64 * 1024 * 1024)
    .execute(&mut *tx)
    .await?;

    for (name, position) in [("Text Channels", 1), ("Voice Channels", 2)] {
        sqlx::query("INSERT INTO categories (name, position, created_at) VALUES (?, ?, ?)")
            .bind(name)
            .bind(position)
            .bind(first_start)
            .execute(&mut *tx)
            .await?;
    }

    for (kind, name, position, category, topic) in [
        ("TEXT", "General Text", 0, 1, "General text channel"),
        ("TEXT", "General Text 2", 1, 1, "General text channel 2"),
        ("VOICE", "General Voice", 0, 2, "General voice channel"),
        ("VOICE", "General Voice 2", 1, 2, "General voice channel 2"),
    ] {
        sqlx::query(
            "INSERT INTO channels (type, name, position, category_id, topic, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(kind)
        .bind(name)
        .bind(position)
        .bind(category)
        .bind(topic)
        .bind(first_start)
        .execute(&mut *tx)
        .await?;
    }

    for (name, is_default) in [("Owner", false), ("Member", true)] {
        sqlx::query(
            "INSERT INTO roles (name, color, is_default, is_persistent,
                                storage_quota_override_enabled, storage_space_quota, created_at)
             VALUES (?, '#FFFFFF', ?, 1, 0, 0, ?)",
        )
        .bind(name)
        .bind(is_default)
        .bind(first_start)
        .execute(&mut *tx)
        .await?;
    }

    // the system user; its password is not a hash, so it can never sign in
    sqlx::query(
        "INSERT INTO users (identity, name, password, bio, last_login_at, created_at)
         VALUES (?, 'Accordance', 'accordance', 'Hey, I am Accordance!', ?, ?)",
    )
    .bind(sha256_hex(&uuid::Uuid::now_v7().to_string()))
    .bind(first_start)
    .bind(first_start)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO messages (channel_id, content, metadata, user_id, created_at)
         VALUES (1, '<p>Welcome to Accordance!</p>', NULL, 1, ?)",
    )
    .bind(first_start)
    .execute(&mut *tx)
    .await?;

    for (role_id, permissions) in [(1, ALL_PERMISSIONS), (2, DEFAULT_ROLE_PERMISSIONS)] {
        for permission in permissions {
            sqlx::query(
                "INSERT INTO role_permissions (role_id, permission, created_at) VALUES (?, ?, ?)",
            )
            .bind(role_id)
            .bind(permission)
            .bind(now_millis())
            .execute(&mut *tx)
            .await?;
        }
    }

    sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (1, 1, ?)")
        .bind(first_start)
        .execute(&mut *tx)
        .await?;

    sqlx::query("INSERT INTO accordance_ownership_claim (id, setup_hash) VALUES (1, ?)")
        .bind(sha256_hex(&original_token))
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;

    // the reference server prints this once, the only way to learn the admin token
    eprintln!(
        "\nThis server has been started for the first time. Save this access token somewhere \
         safe; it will not be shown again. Anyone with it can take over the server:\n\n    \
         {original_token}\n"
    );

    Ok(())
}
