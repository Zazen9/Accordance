//! Drizzle's SQLite migrator, reproduced so one data volume works under either server
//! (`drizzle-orm/sqlite-core/dialect.js` `migrate`, `migrator.js` `readMigrationFiles`):
//!
//! - `__drizzle_migrations(id, hash, created_at)` records each migration with the SHA-256
//!   of its whole file as `hash` and its journal `when` as `created_at`
//! - every journal entry newer than the newest recorded `created_at` runs, all in one
//!   transaction, each file split on the exact `--> statement-breakpoint`
//!
//! As the reference server (`db/migrate.ts`), foreign keys are off on the connection for
//! the run (a rebuild migration's `DROP TABLE` would otherwise cascade away child rows;
//! SQLite ignores the pragma inside a transaction), a snapshot is taken with `VACUUM INTO`
//! before pending migrations when `server.backupDatabase` is on, and foreign key
//! violations are reported afterwards rather than refusing to boot.

use crate::config::Paths;
use sha2::{Digest, Sha256};
use sqlx::{Connection, Row, SqliteConnection};

pub struct Migration {
    pub tag: &'static str,
    pub when: i64,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = include!(concat!(env!("OUT_DIR"), "/migrations.rs"));

const BREAKPOINT: &str = "--> statement-breakpoint";

async fn applied_through(connection: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS \"__drizzle_migrations\" (
            id SERIAL PRIMARY KEY,
            hash text NOT NULL,
            created_at numeric
        )",
    )
    .execute(&mut *connection)
    .await?;

    let last = sqlx::query(
        "SELECT CAST(created_at AS INTEGER) FROM \"__drizzle_migrations\" ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_optional(&mut *connection)
    .await?;

    Ok(last.map(|row| row.get::<i64, _>(0)).unwrap_or(0))
}

fn pending(applied_through: i64) -> impl Iterator<Item = &'static Migration> {
    MIGRATIONS
        .iter()
        .filter(move |migration| migration.when > applied_through)
}

/// applies every pending migration in one transaction; returns the tags it ran
pub async fn apply(connection: &mut SqliteConnection) -> Result<Vec<&'static str>, sqlx::Error> {
    let through = applied_through(connection).await?;
    let mut transaction = connection.begin().await?;
    let mut ran = Vec::new();

    for migration in pending(through) {
        for statement in migration.sql.split(BREAKPOINT) {
            if statement.trim().is_empty() {
                continue;
            }

            sqlx::raw_sql(statement).execute(&mut *transaction).await?;
        }

        let hash = hex::encode(Sha256::digest(migration.sql.as_bytes()));

        sqlx::query(
            "INSERT INTO \"__drizzle_migrations\" (\"hash\", \"created_at\") VALUES (?, ?)",
        )
        .bind(hash)
        .bind(migration.when)
        .execute(&mut *transaction)
        .await?;

        ran.push(migration.tag);
    }

    transaction.commit().await?;
    Ok(ran)
}

pub async fn run(
    connection: &mut SqliteConnection,
    paths: &Paths,
    backup: bool,
) -> Result<(), String> {
    let error = |error: sqlx::Error| format!("migrations: {error}");
    let through = applied_through(connection).await.map_err(error)?;
    let pending: Vec<_> = pending(through).map(|migration| migration.tag).collect();

    if let Some(first) = pending.first() {
        if backup {
            backup_database(connection, paths, first).await?;
        } else {
            tracing::warn!(
                "applying {} migration(s) with server.backupDatabase off",
                pending.len()
            );
        }
    }

    match apply(connection).await {
        Ok(ran) => {
            for tag in ran {
                tracing::info!("Migration {tag} ran");
            }
        }
        Err(cause) => {
            tracing::error!(
                "migration failed while applying {}; the database was rolled back: {cause}",
                pending.join(", ")
            );
            return Err(error(cause));
        }
    }

    report_foreign_key_violations(connection).await;
    Ok(())
}

/// `VACUUM INTO` a snapshot named like the reference server's, once per pending state
async fn backup_database(
    connection: &mut SqliteConnection,
    paths: &Paths,
    first_pending: &str,
) -> Result<(), String> {
    if !paths.db.exists() || std::fs::metadata(&paths.db).map(|m| m.len()).unwrap_or(0) == 0 {
        return Ok(());
    }

    let suffix = format!(".before-{first_pending}.sqlite");
    let base = "db.sqlite";

    if let Ok(entries) = std::fs::read_dir(&paths.backups) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();

            if name.starts_with(base) && name.ends_with(&suffix) {
                tracing::info!("database already backed up to {}", entry.path().display());
                return Ok(());
            }
        }
    }

    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let target = paths.backups.join(format!("{base}.{millis}{suffix}"));

    sqlx::query("VACUUM INTO ?")
        .bind(target.display().to_string())
        .execute(&mut *connection)
        .await
        .map_err(|error| format!("database backup failed: {error}"))?;

    tracing::info!("database backed up to {}", target.display());
    Ok(())
}

async fn report_foreign_key_violations(connection: &mut SqliteConnection) {
    let Ok(rows) = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(&mut *connection)
        .await
    else {
        return;
    };

    if !rows.is_empty() {
        let mut tables: Vec<String> = rows.iter().map(|row| row.get::<String, _>(0)).collect();
        tables.sort();
        tables.dedup();
        tracing::error!(
            "database has {} row(s) pointing at rows that do not exist, in: {}",
            rows.len(),
            tables.join(", ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn embeds_every_migration_in_journal_order() {
        assert_eq!(MIGRATIONS.len(), 45);
        assert!(
            MIGRATIONS
                .windows(2)
                .all(|pair| pair[0].when < pair[1].when)
        );
    }

    /// the reference server's own record of the same migrations, when its dev database
    /// is present: the hashes and timestamps must be identical, or a data volume would
    /// re-run (or skip) migrations when it moves between servers
    #[tokio::test]
    async fn records_match_the_reference_server() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../accordance/apps/server/data/db.sqlite");

        if !path.exists() {
            eprintln!("skipped: no reference database at {}", path.display());
            return;
        }

        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .read_only(true);
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        let rows = sqlx::query(
            "SELECT hash, CAST(created_at AS INTEGER) AS created_at FROM __drizzle_migrations",
        )
        .fetch_all(&mut connection)
        .await
        .unwrap();
        let reference: HashMap<i64, String> = rows
            .iter()
            .map(|row| (row.get("created_at"), row.get("hash")))
            .collect();

        for migration in MIGRATIONS {
            let Some(hash) = reference.get(&migration.when) else {
                continue;
            };

            assert_eq!(
                hash,
                &hex::encode(Sha256::digest(migration.sql.as_bytes())),
                "{}",
                migration.tag
            );
        }

        assert!(!reference.is_empty());
    }

    #[tokio::test]
    async fn migrates_and_seeds_a_new_database() {
        let pool = crate::db::memory().await;
        let (migrations,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM __drizzle_migrations")
            .fetch_one(&pool)
            .await
            .unwrap();
        let (channels,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM channels")
            .fetch_one(&pool)
            .await
            .unwrap();
        let (owner_permissions,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM role_permissions WHERE role_id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();

        assert_eq!(migrations, 45);
        assert_eq!(channels, 4);
        assert_eq!(owner_permissions, crate::db::seed_permission_count() as i64);
    }
}
