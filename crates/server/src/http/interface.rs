//! The web interface (`http/interface.ts`, `http/manifest.ts`): the Rust web client
//! (`dx build --platform web`) served at `/`, and the install manifest. The reference
//! serves the React client here; the Rust client is served instead (the user's call).
//!
//! The bundle folder is `ACCORDANCE_INTERFACE_PATH`, else `web` beside the executable.
//! Without one, `/` answers 404 and the API works as before.

use super::{json_error, not_found};
use crate::{settings, state::AppState};
use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use regex::Regex;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::LazyLock};
use tower::ServiceExt;
use tower_http::services::ServeFile;

/// report-only, as the reference: the browser logs violations and enforces nothing.
/// `wasm-unsafe-eval` lets the client's WebAssembly compile
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; \
script-src 'self' 'wasm-unsafe-eval' blob:; style-src 'self' 'unsafe-inline'; \
img-src 'self' data: blob: https:; media-src 'self' blob:; font-src 'self' data:; \
connect-src 'self' ws: wss:; worker-src 'self' blob:; frame-ancestors 'none'; \
base-uri 'self'; object-src 'none'";

/// content-hashed bundle files (`assets/app-dxh….wasm`) never change under their name
static HASHED_ASSET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^assets/[^/]+-[\w-]{8,}\.\w+$").unwrap());

/// the client's own artwork, for the manifest when the server has no square logo
const ICON_256: &[u8] = include_bytes!("../../../app/assets/icons/256x256.png");
const ICON_512: &[u8] = include_bytes!("../../../app/assets/icons/512x512.png");

pub fn interface_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("ACCORDANCE_INTERFACE_PATH")
        && !path.is_empty()
    {
        return Some(PathBuf::from(path));
    }
    let beside = std::env::current_exe().ok()?.parent()?.join("web");
    beside.join("index.html").is_file().then_some(beside)
}

/// a bundle file for a GET or HEAD that no route took, `index.html` for `/`
pub async fn serve(request: Request) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return not_found().await;
    }
    let Some(root) = interface_path() else {
        return not_found().await;
    };

    let path = request.uri().path().trim_start_matches('/').to_owned();
    let path = if path.is_empty() {
        "index.html".to_owned()
    } else {
        path
    };
    let decoded = percent_encoding::percent_decode_str(&path).decode_utf8_lossy();

    // only plain relative names inside the bundle
    if decoded
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == ".." || part.contains('\\'))
    {
        return json_error(StatusCode::FORBIDDEN, "Forbidden");
    }
    let file = root.join(decoded.as_ref());
    if !file.is_file() {
        return not_found().await;
    }

    let cache = if HASHED_ASSET.is_match(&decoded) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };

    let service = ServeFile::new(&file)
        .precompressed_br()
        .precompressed_gzip();
    let mut response = match service.oneshot(request).await {
        Ok(response) => response.map(Body::new),
        Err(error) => match error {},
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        "content-security-policy-report-only",
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    response
}

pub async fn icon_256() -> Response {
    icon(ICON_256)
}

pub async fn icon_512() -> Response {
    icon(ICON_512)
}

fn icon(bytes: &'static [u8]) -> Response {
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        bytes,
    )
        .into_response()
}

/// `/manifest.json`: installing the web client as an app, with the server's name and
/// its logo when the logo is an SVG or a square image
pub async fn manifest(State(state): State<AppState>) -> Response {
    let settings = match settings::get(&state).await {
        Ok(settings) => settings,
        Err(error) => {
            tracing::error!("manifest: {error}");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error");
        }
    };
    let name = settings
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Accordance")
        .to_owned();
    let short_name: String = name.chars().take(12).collect();
    let description = settings
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();

    let manifest = json!({
        "name": name,
        "short_name": short_name,
        "description": description,
        "start_url": "/",
        "display": "standalone",
        "background_color": "#0e1730",
        "theme_color": "#0e1730",
        "icons": icons(&state, settings.get("logo")),
    });

    (
        [
            (header::CONTENT_TYPE, "application/manifest+json"),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        manifest.to_string(),
    )
        .into_response()
}

fn icons(state: &AppState, logo: Option<&Value>) -> Value {
    let defaults = json!([
        { "src": "/icon-256.png", "sizes": "256x256", "type": "image/png" },
        { "src": "/icon-512.png", "sizes": "512x512", "type": "image/png" },
    ]);
    let Some(logo) = logo.filter(|logo| !logo.is_null()) else {
        return defaults;
    };
    let (Some(name), Some(mime)) = (
        logo.get("name").and_then(Value::as_str),
        logo.get("mimeType").and_then(Value::as_str),
    ) else {
        return defaults;
    };
    let src = format!(
        "/public/{}",
        percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC)
    );

    if mime == "image/svg+xml" {
        return json!([{ "src": src, "sizes": "any", "type": mime, "purpose": "any" }]);
    }

    match imagesize::size(state.paths.public.join(name)) {
        Ok(size) if size.width == size.height && size.width > 0 => json!([{
            "src": src,
            "sizes": format!("{}x{}", size.width, size.height),
            "type": mime,
            "purpose": "any",
        }]),
        _ => defaults,
    }
}
