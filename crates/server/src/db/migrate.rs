//! Drizzle's SQLite migrator, reproduced so existing databases keep working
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
use sqlx::{Connection, Row, SqliteConnection, sqlite::SqliteConnectOptions};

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

/// Make a new snapshot for each attempt. Only publish a durable, checked file
/// under the final backup name. An interrupted attempt can leave a .partial file.
async fn backup_database(
    connection: &mut SqliteConnection,
    paths: &Paths,
    first_pending: &str,
) -> Result<(), String> {
    let error = |cause: &dyn std::fmt::Display| {
        format!(
            "database backup in {} failed: {cause}",
            paths.backups.display()
        )
    };
    let snapshot = tempfile::Builder::new()
        .prefix(".db.sqlite.")
        .suffix(".partial")
        .tempfile_in(&paths.backups)
        .map_err(|cause| error(&cause))?;
    let snapshot_path = snapshot
        .path()
        .to_str()
        .ok_or_else(|| error(&"snapshot path is not valid UTF-8"))?;

    sqlx::query("VACUUM INTO ?")
        .bind(snapshot_path)
        .execute(&mut *connection)
        .await
        .map_err(|cause| error(&cause))?;

    let options = SqliteConnectOptions::new()
        .filename(snapshot.path())
        .read_only(true);
    let mut check = SqliteConnection::connect_with(&options)
        .await
        .map_err(|cause| error(&cause))?;
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check(1)")
        .fetch_one(&mut check)
        .await
        .map_err(|cause| error(&cause))?;
    check.close().await.map_err(|cause| error(&cause))?;
    if integrity != "ok" {
        return Err(error(&integrity));
    }

    // VACUUM INTO can return before the operating system flushes the new file.
    snapshot
        .as_file()
        .sync_all()
        .map_err(|cause| error(&cause))?;
    let target = paths.backups.join(format!(
        "db.sqlite.{}.before-{first_pending}.sqlite",
        uuid::Uuid::now_v7(),
    ));
    snapshot
        .persist_noclobber(&target)
        .map_err(|cause| error(&cause))?;
    #[cfg(unix)]
    std::fs::File::open(&paths.backups)
        .and_then(|directory| directory.sync_all())
        .map_err(|cause| error(&cause))?;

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

    #[test]
    fn embeds_every_migration_in_journal_order() {
        assert_eq!(MIGRATIONS.len(), 49);
        assert!(
            MIGRATIONS
                .windows(2)
                .all(|pair| pair[0].when < pair[1].when)
        );
    }

    /// the hashes and times existing databases recorded. Changing a migration that has
    /// already run would make a database run it again or skip it, so add a new one instead
    #[test]
    fn released_migrations_have_not_changed() {
        #[derive(serde::Deserialize)]
        struct Recorded {
            when: i64,
            hash: String,
        }

        let recorded: Vec<Recorded> = serde_json::from_str(include_str!(
            "../../../../tools/fixtures/migration-ledger.json"
        ))
        .unwrap();

        assert_eq!(recorded.len(), 45);

        for (recorded, migration) in recorded.iter().zip(MIGRATIONS) {
            let hash = hex::encode(Sha256::digest(migration.sql.as_bytes()));

            assert_eq!(recorded.when, migration.when, "{}", migration.tag);
            assert_eq!(recorded.hash, hash, "{}", migration.tag);
        }
    }

    #[tokio::test]
    async fn upgrade_takes_a_fresh_snapshot_and_restores_it() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::with_storage(directory.path().into(), directory.path().into());
        std::fs::create_dir(&paths.backups).unwrap();
        let first = MIGRATIONS[0].tag;
        let stale = paths
            .backups
            .join(format!("db.sqlite.stale.before-{first}.sqlite"));
        let interrupted = paths.backups.join(".db.sqlite.interrupted.partial");
        std::fs::write(&interrupted, b"partial snapshot").unwrap();
        // Older versions could publish this empty file under the final name.
        std::fs::write(&stale, []).unwrap();

        let mut connection = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&paths.db)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE backup_probe (value TEXT); INSERT INTO backup_probe VALUES ('first')",
        )
        .execute(&mut connection)
        .await
        .unwrap();
        backup_database(&mut connection, &paths, first)
            .await
            .unwrap();

        // An existing valid snapshot can also be stale after an aborted upgrade.
        sqlx::query("INSERT INTO backup_probe VALUES ('after first attempt')")
            .execute(&mut connection)
            .await
            .unwrap();
        run(&mut connection, &paths, true).await.unwrap();
        assert_eq!(
            applied_through(&mut connection).await.unwrap(),
            MIGRATIONS.last().unwrap().when
        );

        let mut snapshots: Vec<_> = std::fs::read_dir(&paths.backups)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sqlite") && *path != stale)
            .collect();
        assert_eq!(snapshots.len(), 2);
        snapshots.sort();

        let restored_path = directory.path().join("restored.sqlite");
        std::fs::copy(snapshots.last().unwrap(), &restored_path).unwrap();
        let mut restored =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&restored_path))
                .await
                .unwrap();
        assert_eq!(applied_through(&mut restored).await.unwrap(), 0);
        let restored_rows: Vec<String> =
            sqlx::query_scalar("SELECT value FROM backup_probe ORDER BY rowid")
                .fetch_all(&mut restored)
                .await
                .unwrap();
        assert_eq!(restored_rows, ["first", "after first attempt"]);
        assert_eq!(apply(&mut restored).await.unwrap().len(), MIGRATIONS.len());
        assert_eq!(std::fs::read(&interrupted).unwrap(), b"partial snapshot");
    }

    #[tokio::test]
    async fn backup_failure_stops_migrations() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths::with_storage(directory.path().into(), directory.path().into());
        std::fs::write(&paths.backups, b"not a directory").unwrap();
        let mut connection = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&paths.db)
                .create_if_missing(true),
        )
        .await
        .unwrap();

        let error = run(&mut connection, &paths, true).await.unwrap_err();
        assert!(error.contains("database backup"));
        assert_eq!(applied_through(&mut connection).await.unwrap(), 0);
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

        assert_eq!(migrations as usize, MIGRATIONS.len());
        assert_eq!(channels, 4);
        assert_eq!(owner_permissions, crate::db::seed_permission_count() as i64);
    }
}
