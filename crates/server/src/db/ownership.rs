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
    sqlx::query(
        "INSERT OR IGNORE INTO accordance_ownership_claim (id, setup_hash)
         SELECT 1, CASE WHEN EXISTS (
             SELECT 1 FROM user_roles WHERE role_id = ?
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
         AND NOT EXISTS (SELECT 1 FROM user_roles WHERE role_id = ?)",
    )
    .bind(OWNER_ROLE_ID)
    .fetch_one(pool)
    .await
}

/// Keep the shared role representation while enforcing ownership at the database boundary.
pub async fn enforce(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let owner_was_default: bool = sqlx::query_scalar("SELECT is_default FROM roles WHERE id = ?")
        .bind(OWNER_ROLE_ID)
        .fetch_one(&mut *tx)
        .await?;
    if owner_was_default {
        sqlx::query("UPDATE roles SET is_default = 0 WHERE id = ?")
            .bind(OWNER_ROLE_ID)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE roles SET is_default = 1 WHERE id = 2
             AND NOT EXISTS (SELECT 1 FROM roles WHERE is_default = 1)",
        )
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE invites SET role_id = NULL WHERE role_id = ?")
        .bind(OWNER_ROLE_ID)
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(
        "CREATE TRIGGER IF NOT EXISTS accordance_single_owner
         BEFORE INSERT ON user_roles
         WHEN NEW.role_id = 1 AND EXISTS (SELECT 1 FROM user_roles WHERE role_id = 1)
         BEGIN SELECT RAISE(ABORT, 'Server already has an owner'); END;
         CREATE TRIGGER IF NOT EXISTS accordance_no_owner_default
         BEFORE UPDATE OF is_default ON roles WHEN NEW.id = 1 AND NEW.is_default <> 0
         BEGIN SELECT RAISE(ABORT, 'Owner cannot be the default role'); END;",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

#[derive(Debug, PartialEq, Eq)]
pub enum Transfer {
    Done,
    Forbidden,
    InvalidTarget,
}

pub async fn transfer(
    pool: &SqlitePool,
    actor: i64,
    target: i64,
) -> Result<(Transfer, Vec<i64>), sqlx::Error> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let owners: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM user_roles WHERE role_id = ?")
        .bind(OWNER_ROLE_ID)
        .fetch_all(&mut *tx)
        .await?;
    if !owners.contains(&actor) {
        return Ok((Transfer::Forbidden, Vec::new()));
    }
    let eligible: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND banned = 0 AND identity <> ?)",
    )
    .bind(target)
    .bind(crate::queries::DELETED_USER_IDENTITY_AND_NAME)
    .fetch_one(&mut *tx)
    .await?;
    if !eligible || super::system_user::is(&mut *tx, target).await? {
        return Ok((Transfer::InvalidTarget, Vec::new()));
    }
    sqlx::query("DELETE FROM user_roles WHERE role_id = ?")
        .bind(OWNER_ROLE_ID)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (?, ?, ?)")
        .bind(target)
        .bind(OWNER_ROLE_ID)
        .bind(now_millis())
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE accordance_ownership_claim SET setup_hash = NULL WHERE id = 1")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((Transfer::Done, owners))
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
         WHERE NOT EXISTS (SELECT 1 FROM user_roles WHERE role_id = ?)",
    )
    .bind(OWNER_ROLE_ID)
    .fetch_optional(&mut *tx)
    .await?
    .flatten();
    let Some(setup_hash) = setup_hash else {
        return Ok(Claim::AlreadyClaimed);
    };
    if super::system_user::is(&mut *tx, user_id).await? {
        return Ok(Claim::AlreadyClaimed);
    }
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
    async fn ownership_transfer_is_atomic_and_consolidates_legacy_owners() {
        let pool = super::super::memory().await;
        sqlx::raw_sql(
            "INSERT INTO users (id, identity, name, password, created_at, last_login_at)
             VALUES (10, 'first', 'First', 'unused', 0, 0),
                    (11, 'second', 'Second', 'unused', 0, 0),
                    (12, 'next', 'Next', 'unused', 0, 0);
             DROP TRIGGER accordance_single_owner;
             INSERT INTO user_roles (user_id, role_id, created_at) VALUES (10, 1, 0), (11, 1, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        super::enforce(&pool).await.unwrap();

        use super::Transfer;
        assert_eq!(
            super::transfer(&pool, 12, 12).await.unwrap().0,
            Transfer::Forbidden
        );
        assert_eq!(
            super::transfer(&pool, 10, 1).await.unwrap().0,
            Transfer::InvalidTarget
        );
        assert_eq!(
            super::transfer(&pool, 10, 12).await.unwrap().0,
            Transfer::Done
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT user_id FROM user_roles WHERE role_id = 1")
                .fetch_all(&pool)
                .await
                .unwrap(),
            [12],
        );
        assert!(
            sqlx::query("INSERT INTO user_roles (user_id, role_id, created_at) VALUES (10, 1, 0)")
                .execute(&pool)
                .await
                .is_err()
        );
        assert!(
            sqlx::query("UPDATE roles SET is_default = 1 WHERE id = 1")
                .execute(&pool)
                .await
                .is_err()
        );
    }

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
