//! The HTTP routes (`apps/server/src/http`) and the tRPC WebSocket at `/`. S1 has
//! `/healthz`, `/info` and `/login`; uploads, `/public`, OIDC, the media proxy and the
//! plugin routes follow in later phases.

pub(crate) mod attachment_session;
mod interface;
pub(crate) mod login;

use crate::{rate_limits::HttpLimit, settings, state::AppState, trpc};
use axum::{
    Json, Router,
    extract::{ConnectInfo, Query, Request, State, WebSocketUpgrade},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{collections::HashMap, net::SocketAddr};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(root))
        .route("/healthz", get(healthz))
        .route("/manifest.json", get(interface::manifest))
        .route("/icon-256.png", get(interface::icon_256))
        .route("/icon-512.png", get(interface::icon_512))
        .route("/info", get(info))
        .route(
            "/login",
            post(login::login).route_layer(axum::middleware::from_fn_with_state(
                state.clone(),
                login::limit,
            )),
        )
        .route(
            "/upload",
            post(crate::files::upload).route_layer(middleware::from_fn_with_state(
                (state.clone(), HttpLimit::Upload),
                limit_http,
            )),
        )
        .route(
            "/public/{*path}",
            get(crate::files::public).merge(
                post(attachment_session::login)
                    .route_layer(middleware::from_fn_with_state(state.clone(), login::limit)),
            ),
        )
        .route(
            "/attachment-session",
            post(attachment_session::exchange).delete(attachment_session::clear),
        )
        .route(
            "/media-proxy",
            get(crate::media_preview::proxy).route_layer(middleware::from_fn_with_state(
                (state.clone(), HttpLimit::MediaProxy),
                limit_http,
            )),
        )
        .fallback(interface::serve)
        .layer(axum::middleware::from_fn(preflight))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            transport_security,
        ))
        .layer(axum::middleware::map_response(common_headers))
        .with_state(state)
}

fn client_ip(state: &AppState, peer: SocketAddr, headers: &HeaderMap) -> std::net::IpAddr {
    crate::client_address::resolve(peer.ip(), headers, &state.config.server.trusted_proxies)
}

fn too_many_requests(wait: std::time::Duration, message: &str) -> Response {
    let mut response = json_error(StatusCode::TOO_MANY_REQUESTS, message);
    let seconds = wait.as_millis().div_ceil(1000).max(1);
    response.headers_mut().insert(
        header::RETRY_AFTER,
        HeaderValue::from_str(&seconds.to_string()).expect("decimal retry duration"),
    );
    response
}

async fn limit_http(
    State((state, route)): State<(AppState, HttpLimit)>,
    request: Request,
    next: Next,
) -> Response {
    if let Some(ConnectInfo(peer)) = request.extensions().get::<ConnectInfo<SocketAddr>>()
        && let Err(wait) = state
            .rate_limits
            .check_http(route, client_ip(&state, *peer, request.headers()))
    {
        let message = match route {
            HttpLimit::Upload => "Too many uploads. Please try again shortly.",
            HttpLimit::MediaProxy => "Too many media requests. Please try again shortly.",
        };
        return too_many_requests(wait, message);
    }
    next.run(request).await
}

/// HSTS for a year on requests a trusted proxy received over HTTPS
const HSTS: &str = "max-age=31536000";

/// transport encryption behind a reverse proxy (S4 slice F, `docs/REVERSE_PROXY.md`):
/// a request counts as secure when a trusted proxy reports it arrived over HTTPS, and
/// then carries HSTS. Plain HTTP is accepted from clients on the server's own machine or
/// network; from a public address it is refused unless `server.allowInsecureHttp` is on.
/// `/healthz` answers either way, for uptime checks
async fn transport_security(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(ConnectInfo(peer)) = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .copied()
    else {
        return next.run(request).await;
    };
    let server = &state.config.server;
    let headers = request.headers();
    let secure = crate::client_address::is_trusted(peer.ip(), &server.trusted_proxies)
        && crate::client_address::forwarded_proto(headers).as_deref() == Some("https");
    let client = client_ip(&state, peer, headers);

    if !secure
        && !server.allow_insecure_http
        && !crate::client_address::is_local(client)
        && request.uri().path() != "/healthz"
    {
        return json_error(
            StatusCode::FORBIDDEN,
            "This server only accepts encrypted connections from the internet. Connect with https:// through its address.",
        );
    }

    request
        .extensions_mut()
        .insert(attachment_session::Secure(secure));
    let mut response = next.run(request).await;
    if secure {
        response.headers_mut().insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static(HSTS),
        );
    }
    response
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
    let version = HeaderValue::from_static(env!("ACCORDANCE_SERVER_VERSION"));

    headers.insert("access-control-allow-origin", HeaderValue::from_static("*"));
    headers.insert(
        "access-control-allow-methods",
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    headers.insert(
        "access-control-allow-headers",
        HeaderValue::from_static("*, Authorization"),
    );
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers
        .entry("referrer-policy")
        .or_insert(HeaderValue::from_static("strict-origin-when-cross-origin"));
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
    request: Request,
) -> Response {
    // a plain GET of `/` is the web client
    let Ok(upgrade) = upgrade else {
        return interface::serve(request).await;
    };

    let expects_params = query.get("connectionParams").map(String::as_str) == Some("1");
    let ip = client_ip(&state, address, &headers);
    let address = SocketAddr::new(ip, address.port());
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    // Register before handing the socket off so shutdown cannot miss an upgrade.
    let connection = state.tasks.token();
    upgrade.on_upgrade(move |socket| async move {
        let _connection = connection;
        trpc::serve(state, socket, address, user_agent, expects_params).await;
    })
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
            // single sign-on was dropped (docs/PLAN.md); the fields stay for clients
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
