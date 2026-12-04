//! The SQLite database, shared with the reference server: same file, schema, migrations
//! and pragmas (`db/index.ts`).

pub mod account_deletion;
mod migrate;
pub mod ownership;
mod seed;
pub mod system_user;

use crate::config::{Config, Paths};
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{str::FromStr, time::Duration};

pub use seed::{ALL_PERMISSIONS, now_millis};

#[cfg(test)]
pub fn seed_permission_count() -> usize {
    seed::ALL_PERMISSIONS.len()
}

fn options(paths: &Paths) -> Result<SqliteConnectOptions, sqlx::Error> {
    Ok(
        SqliteConnectOptions::from_str(&format!("sqlite://{}", paths.db.display()))?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5)),
    )
}

/// migrates (on one connection with foreign keys off, see `migrate`), seeds a new
/// database, then opens the pool with foreign keys on
pub async fn open(paths: &Paths, config: &Config) -> Result<SqlitePool, String> {
    let error = |error: sqlx::Error| format!("database {}: {error}", paths.db.display());

    {
        use sqlx::Connection;

        let mut connection = sqlx::SqliteConnection::connect_with(
            &options(paths).map_err(error)?.foreign_keys(false),
        )
        .await
        .map_err(error)?;

        migrate::run(&mut connection, paths, config.server.backup_database).await?;
        connection.close().await.map_err(error)?;
    }

    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options(paths).map_err(error)?.foreign_keys(true))
        .await
        .map_err(error)?;

    ownership::create_table(&pool).await.map_err(error)?;
    seed::run(&pool).await.map_err(error)?;
    system_user::secure(&pool).await.map_err(error)?;
    ownership::initialize_existing(&pool).await.map_err(error)?;
    ownership::enforce(&pool).await.map_err(error)?;
    account_deletion::initialize(&pool).await.map_err(error)?;

    Ok(pool)
}

/// a fresh, migrated and seeded database in memory, for tests
#[cfg(test)]
pub async fn memory() -> SqlitePool {
    use sqlx::Connection;

    // one shared in-memory database for every pool connection
    let name = format!(
        "file:accordance-test-{}?mode=memory&cache=shared",
        uuid::Uuid::now_v7()
    );
    let options = SqliteConnectOptions::from_str(&name).unwrap();
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options.clone().foreign_keys(true))
        .await
        .unwrap();

    let mut connection = sqlx::SqliteConnection::connect_with(&options.foreign_keys(false))
        .await
        .unwrap();
    migrate::apply(&mut connection).await.unwrap();
    connection.close().await.unwrap();

    ownership::create_table(&pool).await.unwrap();
    seed::run(&pool).await.unwrap();
    system_user::secure(&pool).await.unwrap();
    ownership::initialize_existing(&pool).await.unwrap();
    ownership::enforce(&pool).await.unwrap();
    account_deletion::initialize(&pool).await.unwrap();
    pool
}
