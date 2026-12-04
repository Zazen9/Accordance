//! Rust-only state for retiring the setup credential without rotating signing keys.
//! Kept outside the shared settings schema and Drizzle migration journal.

use super::now_millis;
use crate::queries::OWNER_ROLE_ID;
use sqlx::SqlitePool;

pub async fn create_table(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS accordance_ownership_claim (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             setup_hash TEXT
         )",
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn initialize_existing(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    // Older databases grant the built-in system user (ID 1) the owner role.
    sqlx::query(
        "INSERT OR IGNORE INTO accordance_ownership_claim (id, setup_hash)
         SELECT 1, CASE WHEN EXISTS (
             SELECT 1 FROM user_roles WHERE role_id = ? AND user_id <> 1
         ) THEN NULL ELSE secret_token END
         FROM settings LIMIT 1",
    )
    .bind(OWNER_ROLE_ID)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn can_claim(pool: &SqlitePool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM accordance_ownership_claim WHERE setup_hash IS NOT NULL)
         AND NOT EXISTS (SELECT 1 FROM user_roles WHERE role_id = ? AND user_id <> 1)",
    )
    .bind(OWNER_ROLE_ID)
    .fetch_one(pool)
    .await
}

#[derive(Debug, PartialEq, Eq)]
pub enum Claim {
    Granted,
    InvalidToken,
    AlreadyClaimed,
}

pub async fn claim(
    pool: &SqlitePool,
    user_id: i64,
    token_hash: &str,
) -> Result<Claim, sqlx::Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let setup_hash: Option<String> = sqlx::query_scalar(
        "SELECT setup_hash FROM accordance_ownership_claim
         WHERE NOT EXISTS (SELECT 1 FROM user_roles WHERE role_id = ? AND user_id <> 1)",
    )
    .bind(OWNER_ROLE_ID)
    .fetch_optional(&mut *tx)
    .await?
    .flatten();
    let Some(setup_hash) = setup_hash.filter(|_| user_id != 1) else {
        return Ok(Claim::AlreadyClaimed);
    };
    if !crate::auth::safe_compare(token_hash, &setup_hash) {
        return Ok(Claim::InvalidToken);
    }

    sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (?, ?, ?)")
        .bind(user_id)
        .bind(OWNER_ROLE_ID)
        .bind(now_millis())
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE accordance_ownership_claim SET setup_hash = NULL WHERE id = 1")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Claim::Granted)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn only_one_account_can_claim_and_the_token_stays_retired() {
        let pool = super::super::memory().await;
        for identity in ["fixture-owner", "fixture-other"] {
            sqlx::query(
                "INSERT INTO users (identity, name, password, created_at, last_login_at)
             VALUES (?, 'Fixture owner', 'unused', 0, 0)",
            )
            .bind(identity)
            .execute(&pool)
            .await
            .unwrap();
        }

        use super::Claim;
        let (setup, signing): (String, String) = sqlx::query_as(
            "SELECT setup_hash, secret_token FROM accordance_ownership_claim CROSS JOIN settings",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_ne!(setup, signing);
        assert_eq!(
            super::claim(&pool, 2, &signing).await.unwrap(),
            Claim::InvalidToken
        );
        assert!(super::can_claim(&pool).await.unwrap());
        let (first, second) = tokio::join!(
            super::claim(&pool, 2, &setup),
            super::claim(&pool, 3, &setup)
        );
        let claims = [first.unwrap(), second.unwrap()];
        assert!(claims.contains(&Claim::Granted) && claims.contains(&Claim::AlreadyClaimed));
        sqlx::query("DELETE FROM user_roles WHERE role_id = ?")
            .bind(super::OWNER_ROLE_ID)
            .execute(&pool)
            .await
            .unwrap();
        assert!(!super::can_claim(&pool).await.unwrap());
        assert_eq!(
            super::claim(&pool, 3, &setup).await.unwrap(),
            Claim::AlreadyClaimed
        );
    }
}
