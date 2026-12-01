//! The HTTP routes (`apps/server/src/http`) and the tRPC WebSocket at `/`. S1 has
//! `/healthz`, `/info` and `/login`; uploads, `/public`, OIDC, the media proxy and the
//! plugin routes follow in later phases.

mod login;

use crate::{settings, state::AppState, trpc};
use axum::{
    Json, Router,
    extract::{ConnectInfo, Query, State, WebSocketUpgrade},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{collections::HashMap, net::SocketAddr};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/healthz", get(healthz))
        .route("/info", get(info))
        .route("/login", post(login::login))
        .route("/upload", post(crate::files::upload))
        .route("/public/{*path}", get(crate::files::public))
        .route("/media-proxy", get(crate::media_preview::proxy))
        .fallback(not_found)
        .layer(axum::middleware::from_fn(preflight))
        .layer(axum::middleware::map_response(common_headers))
        .with_state(state)
}

/// an `OPTIONS` request is answered with 204 and the CORS headers, whatever the path, as
/// the reference does, so browsers on another origin pass their preflight
async fn preflight(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if request.method() == axum::http::Method::OPTIONS {
        return StatusCode::NO_CONTENT.into_response();
    }

    next.run(request).await
}

/// the headers every reference response carries (`createHttpServer`), with CORS for
/// the default `allowedOrigins = *`
async fn common_headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    let version = HeaderValue::from_static(env!("CARGO_PKG_VERSION"));

    headers.insert("access-control-allow-origin", HeaderValue::from_static("*"));
    headers.insert(
        "access-control-allow-methods",
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    headers.insert(
        "access-control-allow-headers",
        HeaderValue::from_static("*"),
    );
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers.insert(
        "referrer-policy",
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert("x-accordance-version", version.clone());
    headers.insert("x-sharkord-version", version);
    response
}

/// `{ "error": message }` with `Cache-Control: no-store`, as `sendJsonError`
pub fn json_error(status: StatusCode, message: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "error": message })),
    )
        .into_response()
}

/// `{ "errors": { field: message } }`, as `sendJsonFieldErrors`
pub fn field_errors(errors: impl IntoIterator<Item = (&'static str, String)>) -> Response {
    let errors: serde_json::Map<String, Value> = errors
        .into_iter()
        .map(|(field, message)| (field.to_owned(), Value::String(message)))
        .collect();

    (
        StatusCode::BAD_REQUEST,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "errors": errors })),
    )
        .into_response()
}

async fn not_found() -> Response {
    json_error(StatusCode::NOT_FOUND, "Not found")
}

/// the tRPC WebSocket; the reference server serves the web client here for plain GETs,
/// which comes with the interface in a later phase
async fn root(
    State(state): State<AppState>,
    ConnectInfo(address): ConnectInfo<SocketAddr>,
    Query(query): Query<HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return not_found().await;
    };

    let expects_params = query.get("connectionParams").map(String::as_str) == Some("1");
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    upgrade
        .on_upgrade(move |socket| trpc::serve(state, socket, address, user_agent, expects_params))
}

async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok", "timestamp": crate::db::now_millis() }))
}

/// `TServerInfo` before sign-in; OIDC fields come with OIDC (S4)
async fn info(State(state): State<AppState>) -> Response {
    match settings::get(&state).await {
        Ok(settings) => Json(json!({
            "serverId": settings["serverId"],
            "name": settings["name"],
            "description": settings["description"],
            "logo": settings["logo"],
            "allowNewUsers": settings["allowNewUsers"],
            "oidcEnabled": false,
            "oidcDisableLocalLogin": false,
        }))
        .into_response(),
        Err(error) => {
            tracing::error!("info: {error}");
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
        }
    }
}
