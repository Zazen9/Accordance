//! The Accordance server in Rust. It speaks the reference TypeScript server's contracts
//! (`../accordance/apps/server`): the same tRPC procedures over WebSocket, the same HTTP
//! routes, and the same SQLite database, so the Rust and React clients and existing data
//! volumes work with either server. See `docs/PLAN.md`, "Immediate next steps", S1–S6.

mod auth;
mod config;
mod db;
mod files;
mod http;
mod media_preview;
mod messages;
mod permissions;
mod publishers;
mod queries;
mod sanitize;
mod schema;
mod settings;
mod state;
mod threads;
mod trpc;
mod voice;

use std::net::SocketAddr;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_env("ACCORDANCE_LOG").unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let paths = config::Paths::resolve()?;
    let config = config::load(&paths)?;
    let pool = db::open(&paths, &config).await?;

    // `accordance-server migrate`: bring the database up to date (and seed it when new),
    // then exit, for upgrade checks and container pre-start steps
    if std::env::args().nth(1).as_deref() == Some("migrate") {
        pool.close().await;
        return Ok(());
    }
    let state = state::AppState::new(pool, config.clone(), paths.clone()).await?;

    let app = http::router(state);
    let host = if config.server.host.is_empty() {
        "0.0.0.0"
    } else {
        config.server.host.as_str()
    };
    let address: SocketAddr = format!("{host}:{}", config.server.port).parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;

    tracing::info!(
        "Accordance server v{} on http://{address}/ (data in {})",
        env!("CARGO_PKG_VERSION"),
        paths.data.display()
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;

    Ok(())
}
