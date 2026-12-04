//! The built-in "Accordance" account (user 1), which wrote the welcome message. Nobody
//! signs in as it. Older databases also gave it the owner role, which it never needed.

use sqlx::{Sqlite, SqlitePool};

/// The seed adds it before anyone can register, so it is user 1. It also has a random
/// SHA-256 identity or the seed's placeholder password, neither of which a person has.
pub const IS_SYSTEM: &str = "users.id = 1 AND (users.password = 'accordance'
     OR (length(users.identity) = 64 AND users.identity NOT GLOB '*[^0-9a-f]*'))";

pub async fn is<'e>(
    executor: impl sqlx::Executor<'e, Database = Sqlite>,
    user_id: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND {IS_SYSTEM})"
    ))
    .bind(user_id)
    .fetch_one(executor)
    .await
}

/// Runs at every start, for existing databases: takes away the account's roles and any
/// password that could match. Each change is made only if needed.
pub async fn secure(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query(&format!(
        "DELETE FROM user_roles WHERE user_id IN (SELECT id FROM users WHERE {IS_SYSTEM})"
    ))
    .execute(&mut *tx)
    .await?;
    // plain text where a hash belongs: no password hashes to it
    sqlx::query(&format!(
        "UPDATE users SET password = 'accordance' WHERE {IS_SYSTEM} AND password <> 'accordance'"
    ))
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use crate::{
        auth,
        config::{Config, Paths, ServerConfig, WebRtcConfig},
        http::login,
        queries,
        state::AppState,
    };
    use axum::{body::Bytes, extract::State};

    async fn state() -> AppState {
        let pool = super::super::memory().await;
        let dir = std::env::temp_dir().join(format!("accordance-test-{}", uuid::Uuid::now_v7()));
        let port = std::net::UdpSocket::bind("0.0.0.0:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let config = Config {
            server: ServerConfig {
                host: String::new(),
                port: 0,
                backup_database: false,
                trusted_proxies: Vec::new(),
                rate_limiters_enabled: false,
                allow_insecure_http: false,
            },
            web_rtc: WebRtcConfig {
                port,
                max_bitrate: 1_000_000,
                announced_address: "127.0.0.1".into(),
                internal_announced_address: None,
            },
        };
        let paths = Paths::with_storage(dir.clone(), dir);
        AppState::new(pool, config, paths).await.unwrap()
    }

    async fn login_status(state: &AppState, identity: &str, password: &str) -> u16 {
        let body = serde_json::json!({ "identity": identity, "password": password });
        login::login(State(state.clone()), None, Bytes::from(body.to_string()))
            .await
            .status()
            .as_u16()
    }

    async fn system_identity(state: &AppState) -> String {
        sqlx::query_scalar("SELECT identity FROM users WHERE id = 1")
            .fetch_one(&state.pool)
            .await
            .unwrap()
    }

    async fn roles(pool: &sqlx::SqlitePool, id: i64) -> Vec<i64> {
        queries::get_user_role_ids(pool, id).await.unwrap()
    }

    async fn make_old_password(state: &AppState, password: &str) {
        sqlx::query("UPDATE users SET password = ? WHERE id = 1")
            .bind(password)
            .execute(&state.pool)
            .await
            .unwrap();
    }

    /// the account as older servers left it, with a working password
    async fn make_old(state: &AppState, password: &str) {
        make_old_password(state, password).await;
        sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (1, 1, 0)")
            .execute(&state.pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_new_server_gives_the_account_no_roles() {
        let pool = super::super::memory().await;
        assert!(super::is(&pool, 1).await.unwrap());
        assert!(roles(&pool, 1).await.is_empty());
        // the first owner can still claim the server, and the welcome message is there
        assert!(super::super::ownership::can_claim(&pool).await.unwrap());
        let welcome: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE user_id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(welcome, 1);
    }

    #[tokio::test]
    async fn password_sign_in_is_refused() {
        let state = state().await;
        let identity = system_identity(&state).await;
        for password in ["accordance", "Accordance", &identity] {
            assert_eq!(login_status(&state, &identity, password).await, 400);
        }
        // even with a working password, of either kind
        for hash in [
            auth::hash_password("password123").unwrap(),
            auth::sha256_hex("password123"),
        ] {
            make_old_password(&state, &hash).await;
            assert_eq!(login_status(&state, &identity, "password123").await, 400);
        }
    }

    #[tokio::test]
    async fn a_correctly_signed_token_is_refused() {
        let state = state().await;
        make_old(&state, "accordance").await;
        let token = auth::sign_token(&state.secret, 1, 0).unwrap();
        assert!(
            queries::get_user_by_token(&state, &token)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn signing_up_with_its_name_makes_an_ordinary_account() {
        let state = state().await;
        sqlx::query("UPDATE settings SET allow_new_users = 1")
            .execute(&state.pool)
            .await
            .unwrap();
        assert_eq!(login_status(&state, "Accordance", "password123").await, 200);
        let user = queries::get_user_by_identity(&state.pool, "accordance")
            .await
            .unwrap()
            .unwrap();
        assert_ne!(user.id, 1);
        assert!(!user.system);
        assert_eq!(roles(&state.pool, user.id).await, [2]);
        // and ordinary tokens still work
        let token = auth::sign_token(&state.secret, user.id, user.token_version).unwrap();
        assert!(
            queries::get_user_by_token(&state, &token)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn an_existing_database_is_secured_once_and_people_keep_their_roles() {
        let state = state().await;
        let pool = &state.pool;
        make_old(&state, &auth::sha256_hex("password123")).await;
        sqlx::query(
            "INSERT INTO users (identity, name, password, created_at, last_login_at)
             VALUES ('fixture-owner', 'Fixture owner', 'unused', 0, 0)",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (2, 1, 0)")
            .execute(pool)
            .await
            .unwrap();

        for _ in 0..2 {
            super::secure(pool).await.unwrap();
            assert!(roles(pool, 1).await.is_empty());
            assert_eq!(roles(pool, 2).await, [1]);
            let password: String = sqlx::query_scalar("SELECT password FROM users WHERE id = 1")
                .fetch_one(pool)
                .await
                .unwrap();
            assert_eq!(password, "accordance");
        }
    }

    #[tokio::test]
    async fn a_person_who_is_user_1_is_left_alone() {
        let pool = super::super::memory().await;
        sqlx::query("UPDATE users SET identity = 'river', password = '$argon2id$x' WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (1, 1, 0)")
            .execute(&pool)
            .await
            .unwrap();
        super::secure(&pool).await.unwrap();
        assert!(!super::is(&pool, 1).await.unwrap());
        assert_eq!(roles(&pool, 1).await, [1]);
    }
}
