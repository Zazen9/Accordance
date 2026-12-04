use sqlx::{Sqlite, SqlitePool, Transaction};

pub async fn initialize(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS account_file_deletions (name TEXT PRIMARY KEY NOT NULL)",
    )
    .execute(pool)
    .await?;

    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let legacy = sqlx::query_scalar("SELECT id FROM users WHERE identity = ?")
        .bind(crate::queries::DELETED_USER_IDENTITY_AND_NAME)
        .fetch_optional(&mut *tx)
        .await?;
    if let Some(user_id) = legacy {
        purge(&mut tx, user_id, true).await?;
    }
    tx.commit().await
}

/// Queue disk cleanup in the same transaction that makes the account and files inaccessible.
/// Other members' replies in shared channels remain as standalone messages.
pub async fn purge(
    tx: &mut Transaction<'_, Sqlite>,
    user_id: i64,
    legacy: bool,
) -> Result<(), sqlx::Error> {
    const REMOVED_DMS: &str = "
        SELECT channel_id FROM direct_messages WHERE user_one_id = ?1 OR user_two_id = ?1
        UNION ALL
        SELECT id FROM channels c WHERE ?2 AND c.is_dm_channel = 1
          AND NOT EXISTS (SELECT 1 FROM direct_messages d WHERE d.channel_id = c.id)";

    let enqueue = format!(
        "WITH removed_dms(id) AS ({REMOVED_DMS}),
             removed_messages(id) AS (
                 SELECT id FROM messages WHERE user_id = ?1
                   OR channel_id IN (SELECT id FROM removed_dms)
             )
         INSERT OR IGNORE INTO account_file_deletions (name)
         SELECT f.name FROM files f WHERE f.user_id = ?1 OR (
             EXISTS (SELECT 1 FROM message_files mf JOIN removed_messages r ON r.id = mf.message_id
                     WHERE mf.file_id = f.id)
             AND NOT EXISTS (SELECT 1 FROM message_files mf WHERE mf.file_id = f.id
                             AND mf.message_id NOT IN (SELECT id FROM removed_messages))
             AND NOT EXISTS (SELECT 1 FROM users u WHERE u.avatar_id = f.id OR u.banner_id = f.id)
             AND NOT EXISTS (SELECT 1 FROM emojis e WHERE e.file_id = f.id)
             AND NOT EXISTS (SELECT 1 FROM message_reactions mr WHERE mr.file_id = f.id)
             AND NOT EXISTS (SELECT 1 FROM settings s WHERE s.logo_id = f.id)
         )"
    );
    sqlx::query(&enqueue)
        .bind(user_id)
        .bind(legacy)
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM files WHERE name IN (SELECT name FROM account_file_deletions)")
        .execute(&mut **tx)
        .await?;
    sqlx::query(&format!("DELETE FROM channels WHERE id IN ({REMOVED_DMS})"))
        .bind(user_id)
        .bind(legacy)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "UPDATE messages SET parent_message_id = NULL WHERE user_id <> ?1
         AND parent_message_id IN (SELECT id FROM messages WHERE user_id = ?1)",
    )
    .bind(user_id)
    .execute(&mut **tx)
    .await?;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(user_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn fixture(identity: &str) -> SqlitePool {
        let pool = crate::db::memory().await;
        sqlx::query(
            "INSERT INTO users (id, name, identity, password, created_at, last_login_at)
             VALUES (100, ?, ?, 'unused', 0, 0), (101, 'Other member', 'other', 'unused', 0, 0)",
        )
        .bind(identity)
        .bind(identity)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(
            "INSERT INTO channels (id, name, type, created_at, private, is_dm_channel, position)
             VALUES (100, 'Fixture DM', 'VOICE', 0, 1, 1, 0),
                    (101, 'Orphaned DM', 'VOICE', 0, 1, 1, 0);
             INSERT INTO direct_messages (channel_id, user_one_id, user_two_id, created_at)
             VALUES (100, 100, 101, 0);
             INSERT INTO messages (id, user_id, channel_id, content, created_at)
             VALUES (100, 100, 1, 'deleted author', 0),
                    (101, 101, 1, 'other member reply', 0),
                    (102, 101, 100, 'private conversation', 0);
             UPDATE messages SET parent_message_id = 100 WHERE id = 101;
             INSERT INTO files (id, name, original_name, md5, user_id, size, mime_type, extension, created_at)
             VALUES (100, 'owned.txt', 'owned.txt', 'fixture', 100, 0, 'text/plain', '.txt', 0),
                    (101, 'dm.txt', 'dm.txt', 'fixture', 101, 0, 'text/plain', '.txt', 0),
                    (102, 'kept.txt', 'kept.txt', 'fixture', 101, 0, 'text/plain', '.txt', 0);
             INSERT INTO message_files (message_id, file_id, created_at)
             VALUES (100, 100, 0), (102, 101, 0), (101, 102, 0), (102, 102, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    async fn assert_purged(pool: &SqlitePool) {
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE id >= 100")
                .fetch_all(pool)
                .await
                .unwrap(),
            [101]
        );
        assert_eq!(
            sqlx::query_as::<_, (i64, Option<i64>)>(
                "SELECT id, parent_message_id FROM messages WHERE id >= 100"
            )
            .fetch_all(pool)
            .await
            .unwrap(),
            [(101, None)]
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT id FROM files WHERE id >= 100")
                .fetch_all(pool)
                .await
                .unwrap(),
            [102]
        );
        assert_eq!(
            sqlx::query_scalar::<_, String>(
                "SELECT name FROM account_file_deletions ORDER BY name"
            )
            .fetch_all(pool)
            .await
            .unwrap(),
            ["dm.txt", "owned.txt"]
        );
    }

    #[tokio::test]
    async fn purges_account_and_direct_messages_and_unlinks_files() {
        let pool = fixture("removed-member").await;
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        purge(&mut tx, 100, false).await.unwrap();
        tx.commit().await.unwrap();
        assert_purged(&pool).await;

        let path = std::env::temp_dir().join(format!("accordance-delete-{}", uuid::Uuid::now_v7()));
        tokio::fs::create_dir(&path).await.unwrap();
        tokio::fs::write(path.join("owned.txt"), "").await.unwrap();
        // Simulate a failed unlink, and a stored file already removed in a previous run.
        tokio::fs::create_dir(path.join("dm.txt")).await.unwrap();
        crate::jobs::cleanup_account_files(&pool, &path)
            .await
            .unwrap();
        assert!(!path.join("owned.txt").exists());
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT name FROM account_file_deletions")
                .fetch_all(&pool)
                .await
                .unwrap(),
            ["dm.txt"]
        );
        tokio::fs::remove_dir(path.join("dm.txt")).await.unwrap();
        crate::jobs::cleanup_account_files(&pool, &path)
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM account_file_deletions")
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );
        tokio::fs::remove_dir(path).await.unwrap();
    }

    #[tokio::test]
    async fn removes_the_legacy_placeholder_and_its_history_on_startup() {
        let pool = fixture(crate::queries::DELETED_USER_IDENTITY_AND_NAME).await;
        initialize(&pool).await.unwrap();
        initialize(&pool).await.unwrap();
        assert_purged(&pool).await;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM channels WHERE id >= 100")
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );
    }
}
