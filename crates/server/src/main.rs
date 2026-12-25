//! The Accordance server in Rust. Its tRPC procedures, HTTP routes and SQLite database
//! began as those of the TypeScript server, which "reference" means in this code. See `docs/PLAN.md`.

mod activity_log;
mod auth;
mod client_address;
mod config;
mod db;
mod files;
mod http;
mod jobs;
mod login_limits;
mod media_preview;
mod messages;
mod permissions;
mod publishers;
mod queries;
mod rate_limits;
mod sanitize;
mod schema;
mod sessions;
mod settings;
mod settings_file;
mod state;
mod threads;
mod thumbnails;
mod trpc;
mod voice;

use std::{net::SocketAddr, time::Duration};
use tracing_subscriber::EnvFilter;

// Leave time for the runtime to exit before Docker's usual 10 s kill deadline.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(7);

async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_env("ACCORDANCE_LOG").unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let paths = config::Paths::resolve()?;
    let config = config::load(&paths)?;

    // `accordance-server healthcheck`: exits 0 while this server answers `/healthz`, for
    // the container health check (the image has no curl)
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        let url = format!("http://127.0.0.1:{}/healthz", config.server.port);
        let healthy = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(3))
            .build()?
            .get(&url)
            .send()
            .await
            .is_ok_and(|response| response.status().is_success());

        std::process::exit(if healthy { 0 } else { 1 });
    }
    let pool = db::open(&paths, &config).await?;

    // `accordance-server migrate`: bring the database up to date (and seed it when new),
    // then exit, for upgrade checks and container pre-start steps
    if std::env::args().nth(1).as_deref() == Some("migrate") {
        pool.close().await;
        return Ok(());
    }
    let state = state::AppState::new(pool, config.clone(), paths.clone()).await?;

    state
        .activity
        .log("SERVER_STARTED", None, activity_log::empty());
    settings_file::start(&state).await?;
    jobs::start(state.clone());
    let app = http::router(state.clone());
    let host = if config.server.host.is_empty() {
        "0.0.0.0"
    } else {
        config.server.host.as_str()
    };
    let address: SocketAddr = format!("{host}:{}", config.server.port).parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;

    tracing::info!(
        "Accordance server v{} on http://{address}/ (data in {}, files in {})",
        env!("ACCORDANCE_SERVER_VERSION"),
        paths.data.display(),
        paths.storage.display()
    );

    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(state.shutdown.clone().cancelled_owned())
    .into_future();
    tokio::pin!(server);
    tokio::select! {
        result = shutdown_signal() => result?,
        result = &mut server => return Ok(result?),
    }

    tracing::info!("Stopping the server");
    state.shutdown.cancel();
    // Axum drains HTTP, but upgraded WebSockets and background workers
    // live outside the HTTP server. Finish them before closing SQLite.
    let drain = async {
        server.await?;
        state.tasks.close();
        state.tasks.wait().await;
        state.activity.shutdown().await;
        state.pool.close().await;
        Ok::<_, std::io::Error>(())
    };
    match tokio::time::timeout(DRAIN_TIMEOUT, drain).await {
        Ok(result) => result?,
        Err(_) => tracing::warn!("Shutdown deadline reached, dropping remaining connections"),
    }
    Ok(())
}
