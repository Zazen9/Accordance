//! Outbound requests from message previews and the signed media proxy. Each hop
//! resolves once and pins a checked public IP while retaining the hostname for TLS.

use crate::{
    db::now_millis, files::INLINE_MIME_TYPES, http::json_error, publishers, settings,
    state::AppState,
};
use axum::{
    body::Body,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};
use hmac::{Hmac, Mac};
use regex::Regex;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    io,
    net::{IpAddr, SocketAddr},
    sync::LazyLock,
    time::Duration,
};
use tokio::sync::Semaphore;

const MAX_LINKS: usize = 4;
const MAX_HTML: usize = 512 * 1024;
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(3);
static PREVIEWS: Semaphore = Semaphore::const_new(4);
static PROXIES: Semaphore = Semaphore::const_new(32);

pub fn sign(secret: &str, url: &str) -> String {
    hex::encode(signature(secret, url).finalize().into_bytes())
}

fn signature(secret: &str, url: &str) -> Hmac<sha2::Sha256> {
    let mut mac = Hmac::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(b"media-proxy:");
    mac.update(url.as_bytes());
    mac
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return public_ip(mapped.into());
            }
            let [a, b, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!((a, b), (0x2001, 0..=0x01ff | 0x0db8) | (0x2002 | 0x3fff, _))
        }
    }
}

fn validate_url(url: &Url) -> Option<()> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?.trim_matches(['[', ']']);
    if let Ok(ip) = host.parse::<IpAddr>()
        && !public_ip(ip)
    {
        return None;
    }
    Some(())
}

async fn fetch(
    mut url: Url,
    range: Option<&HeaderValue>,
    redirects: usize,
    timeout: Duration,
) -> Option<reqwest::Response> {
    for _ in 0..=redirects {
        validate_url(&url)?;
        let host = url.host_str()?.trim_matches(['[', ']']);
        let port = url.port_or_known_default()?;
        let mut client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(timeout);
        if host.parse::<IpAddr>().is_err() {
            let mut resolved = tokio::net::lookup_host((host, port)).await.ok()?;
            let first = resolved.next()?;
            if !public_ip(first.ip()) || resolved.any(|addr| !public_ip(addr.ip())) {
                return None;
            }
            client = client.resolve(host, SocketAddr::new(first.ip(), port));
        }
        let mut request = client
            .build()
            .ok()?
            .get(url.clone())
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some(range) = range {
            request = request.header(header::RANGE, range);
        }
        let response = request.send().await.ok()?;
        if response.status().is_redirection()
            && let Some(location) = response.headers().get(header::LOCATION)
        {
            url = url.join(location.to_str().ok()?).ok()?;
            continue;
        }
        return Some(response);
    }
    None
}

#[derive(Deserialize)]
pub struct ProxyQuery {
    url: Option<String>,
    signature: Option<String>,
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name)?.to_str().ok()
}

fn mime(headers: &HeaderMap) -> String {
    header_text(headers, header::CONTENT_TYPE)
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

pub async fn proxy(
    State(state): State<AppState>,
    Query(query): Query<ProxyQuery>,
    headers: HeaderMap,
) -> Response {
    let Ok(settings) = settings::get(&state).await else {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error");
    };
    if settings["storageMediaProxyEnabled"].as_bool() != Some(true) {
        return json_error(StatusCode::NOT_FOUND, "Not found");
    }
    let signed = query
        .url
        .as_deref()
        .zip(query.signature.as_deref())
        .filter(|(url, mac)| {
            !url.is_empty()
                && mac.len() == 64
                && !mac.bytes().any(|b| b.is_ascii_uppercase())
                && hex::decode(mac)
                    .is_ok_and(|bytes| signature(&state.secret, url).verify_slice(&bytes).is_ok())
        });
    let Some((url, _)) = signed else {
        return json_error(StatusCode::FORBIDDEN, "Forbidden");
    };
    let Ok(permit) = PROXIES.try_acquire() else {
        return json_error(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many media requests. Please try again shortly.",
        );
    };
    let timeout = Duration::from_secs(
        settings["storageMediaProxyTimeoutSeconds"]
            .as_u64()
            .unwrap_or(10),
    );
    let redirects = settings["storageMediaProxyMaxRedirects"]
        .as_u64()
        .unwrap_or(3)
        .min(20) as usize;
    let limit = settings["storageMediaProxyMaxSize"].as_u64().unwrap_or(0);
    let upstream = match Url::parse(url) {
        Ok(url) => tokio::time::timeout(
            timeout,
            fetch(url, headers.get(header::RANGE), redirects, timeout),
        )
        .await
        .ok()
        .flatten(),
        Err(_) => None,
    };
    let Some(upstream) =
        upstream.filter(|r| matches!(r.status(), StatusCode::OK | StatusCode::PARTIAL_CONTENT))
    else {
        return json_error(StatusCode::BAD_GATEWAY, "Could not load media");
    };
    let mime = mime(upstream.headers());
    if !INLINE_MIME_TYPES.contains(&mime.as_str()) {
        return json_error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Unsupported media type");
    }
    let upstream_headers = upstream.headers();
    let total = match header_text(upstream_headers, header::CONTENT_RANGE) {
        Some(range) => range
            .rsplit_once('/')
            .and_then(|(_, size)| size.trim().parse::<u64>().ok()),
        None => upstream.content_length(),
    };
    if total.is_some_and(|size| size > limit) {
        return json_error(StatusCode::PAYLOAD_TOO_LARGE, "Media is too large");
    }
    let cache = settings["storageMediaProxyCacheSeconds"]
        .as_u64()
        .unwrap_or(0);
    let mut response = Response::builder()
        .status(upstream.status())
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, format!("public, max-age={cache}"))
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        );
    for name in [
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
    ] {
        if let Some(value) = upstream_headers.get(&name) {
            response = response.header(name, value);
        }
    }
    let chunks = futures::stream::try_unfold(
        (upstream, limit, permit),
        |(mut response, remaining, permit)| async move {
            let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| io::Error::other("upstream media stream failed"))?
            else {
                return Ok::<_, io::Error>(None);
            };
            let remaining = remaining
                .checked_sub(chunk.len() as u64)
                .ok_or_else(|| io::Error::other("media is larger than the proxy limit"))?;
            Ok(Some((chunk, (response, remaining, permit))))
        },
    );
    response
        .body(Body::from_stream(chunks))
        .expect("valid upstream headers")
}

static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(?:https?://|www\.)[^\s<>"']+"#).unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<!--.*?-->|<(?:script|style)\b[^>]*>.*?</(?:script|style)\s*>|<(meta|link|img)\b((?:"[^"]*"|'[^']*'|[^'">])*)>"#).unwrap()
});
static TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<title\b[^>]*>(.*?)</title\s*>").unwrap());
static ATTR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"([^\s=/"'<>]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>]+))"#).unwrap()
});

fn links(content: &str) -> Vec<(String, Url)> {
    let cleaned = crate::sanitize::remove_non_search_text(content);
    let mut seen = HashSet::new();
    LINK.find_iter(&cleaned)
        .filter_map(|found| {
            let text = found
                .as_str()
                .trim_end_matches(['.', ',', ';', '!', '?', ')']);
            let raw = html_escape::decode_html_entities(text);
            let original = if raw.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("www.")) {
                format!("http://{raw}")
            } else {
                raw.into_owned()
            };
            let url = Url::parse(&original).ok()?;
            validate_url(&url)?;
            if url.host_str() == Some("cdn.jsdelivr.net") && url.path().contains("emoji-datasource")
            {
                return None;
            }
            seen.insert(original.clone()).then_some((original, url))
        })
        .take(MAX_LINKS)
        .collect()
}

fn direct_media(path: &str) -> Option<&'static str> {
    match path.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "tiff" | "tif" => {
            Some("image")
        }
        "mp4" | "mkv" | "mov" | "avi" | "wmv" | "flv" | "webm" | "mpeg" | "mpg" | "3gp" => {
            Some("video")
        }
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "alac" => Some("audio"),
        _ => None,
    }
}

fn absolute(base: &Url, raw: &str) -> Option<String> {
    let url = base.join(raw.trim()).ok()?;
    validate_url(&url)?;
    Some(url.into())
}

fn set_text(result: &mut Map<String, Value>, key: &str, text: Option<&str>) {
    if let Some(text) = text.map(str::trim).filter(|s| !s.is_empty()) {
        result.insert(key.into(), Value::from(text));
    }
}

fn set_urls(result: &mut Map<String, Value>, key: &str, values: Vec<String>) {
    let mut seen = HashSet::new();
    let values: Vec<_> = values
        .into_iter()
        .filter(|url| seen.insert(url.clone()))
        .collect();
    if !values.is_empty() {
        result.insert(key.into(), json!(values));
    }
}

fn open_graph(original: &str, base: &Url, content_type: &str, html: &str) -> Value {
    let mut metadata = json!({"kind": "open_graph", "url": original, "mediaType": "website"});
    let result = metadata.as_object_mut().expect("object");
    let mut tags = std::collections::HashMap::<(String, String), Vec<String>>::new();
    for tag in TAG.captures_iter(html) {
        let (Some(name), Some(body)) = (tag.get(1), tag.get(2)) else {
            continue;
        };
        let attrs: std::collections::HashMap<_, _> = ATTR
            .captures_iter(body.as_str())
            .map(|attr| {
                let value = [2, 3, 4]
                    .into_iter()
                    .find_map(|index| attr.get(index))
                    .expect("attribute value");
                (
                    attr[1].to_ascii_lowercase(),
                    html_escape::decode_html_entities(value.as_str()).into_owned(),
                )
            })
            .collect();
        let mut add = |key: &str, field: &str| {
            if let Some(value) = attrs.get(field) {
                tags.entry((name.as_str().to_ascii_lowercase(), key.to_owned()))
                    .or_default()
                    .push(value.clone());
            }
        };
        for key in ["property", "name", "rel"] {
            if let Some(value) = attrs.get(key) {
                let field = if key == "rel" { "href" } else { "content" };
                add(&format!("{key}:{value}"), field);
            }
        }
        if name.as_str().eq_ignore_ascii_case("img") {
            add("src", "src");
        }
    }

    let entries = |tag: &str, key: &str| -> &[String] {
        tags.get(&(tag.to_owned(), key.to_owned()))
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    let meta = |key: &str| entries("meta", key).first().map(String::as_str);
    let og =
        |key: &str| meta(&format!("property:og:{key}")).or_else(|| meta(&format!("name:og:{key}")));
    let title = TITLE
        .captures(html)
        .map(|c| html_escape::decode_html_entities(c.get(1).unwrap().as_str()));
    set_text(result, "title", og("title").or(title.as_deref()));
    set_text(result, "siteName", og("site_name"));
    set_text(
        result,
        "description",
        meta("name:description")
            .or_else(|| meta("name:Description"))
            .or_else(|| meta("property:og:description")),
    );
    if let Some(media) = content_type
        .split('/')
        .next()
        .filter(|t| matches!(*t, "image" | "video" | "audio" | "application"))
    {
        result.insert("mediaType".into(), Value::from(media));
    } else {
        let medium = meta("name:medium").map(|m| if m == "image" { "photo" } else { m });
        set_text(result, "mediaType", medium.or_else(|| og("type")));
    }
    let images = [
        entries("meta", "property:og:image"),
        entries("meta", "name:og:image"),
        entries("link", "rel:image_src"),
        entries("img", "src"),
    ]
    .into_iter()
    .find(|urls| !urls.is_empty())
    .unwrap_or_default();
    set_urls(
        result,
        "images",
        images
            .iter()
            .filter_map(|raw| absolute(base, raw))
            .take(16)
            .collect(),
    );
    let videos = [
        "property:og:video",
        "name:og:video",
        "property:og:video:url",
        "property:og:video:secure_url",
    ];
    set_urls(
        result,
        "videos",
        videos
            .into_iter()
            .flat_map(|key| entries("meta", key))
            .filter_map(|raw| absolute(base, raw))
            .take(16)
            .collect(),
    );
    let mut icons: Vec<_> = ["rel:icon", "rel:shortcut icon", "rel:apple-touch-icon"]
        .into_iter()
        .flat_map(|key| entries("link", key))
        .filter_map(|raw| absolute(base, raw))
        .take(16)
        .collect();
    if icons.is_empty() {
        icons.extend(absolute(base, "/favicon.ico"));
    }
    set_urls(result, "favicons", icons);
    metadata
}

async fn preview(original: String, url: Url) -> Option<Value> {
    if let Some(media) = direct_media(url.path()) {
        let title = url
            .path_segments()?
            .next_back()
            .filter(|s| !s.is_empty())
            .unwrap_or(&original);
        return Some(
            json!({"kind": "media", "url": original, "title": title, "description": "", "mediaType": media}),
        );
    }
    let mut response = fetch(url, None, 3, PREVIEW_TIMEOUT).await?;
    if !response.status().is_success() {
        return None;
    }
    let base = response.url().clone();
    let content_type = mime(response.headers());
    let mut bytes = Vec::new();
    if !matches!(
        content_type.split('/').next(),
        Some("image" | "audio" | "video" | "application")
    ) {
        while let Some(chunk) = response.chunk().await.ok()? {
            if bytes.len() + chunk.len() > MAX_HTML {
                return None;
            }
            bytes.extend_from_slice(&chunk);
        }
    }
    Some(open_graph(
        &original,
        &base,
        &content_type,
        &String::from_utf8_lossy(&bytes),
    ))
}

/// Preview failures are best effort. A conditional write keeps an older job from
/// replacing a newer edit, and the existing publisher applies channel audiences.
pub fn enqueue(
    state: &AppState,
    message_id: i64,
    channel_id: i64,
    content: String,
    edited_at: Option<i64>,
) {
    if !LINK.is_match(&content) {
        return;
    }
    let Ok(permit) = PREVIEWS.try_acquire() else {
        return;
    };
    let state = state.clone();
    tokio::spawn(async move {
        let _permit = permit;
        if !settings::get(&state)
            .await
            .is_ok_and(|settings| settings["enableLinkPreviews"].as_bool() == Some(true))
        {
            return;
        }
        let jobs = links(&content).into_iter().map(|(original, url)| async {
            tokio::time::timeout(PREVIEW_TIMEOUT, preview(original, url))
                .await
                .ok()
                .flatten()
        });
        let metadata: Vec<_> = futures::future::join_all(jobs)
            .await
            .into_iter()
            .flatten()
            .collect();
        if metadata.is_empty() {
            return;
        }
        let result = sqlx::query("UPDATE messages SET metadata = ?, updated_at = ?
                                  WHERE id = ? AND content = ? AND edited_at IS ?
                                  AND EXISTS (SELECT 1 FROM settings WHERE enable_link_previews = 1)")
            .bind(json!(metadata).to_string())
            .bind(now_millis())
            .bind(message_id)
            .bind(&content)
            .bind(edited_at)
            .execute(&state.pool).await;
        if result.is_ok_and(|result| result.rows_affected() == 1) {
            let _ = publishers::publish_message(&state, message_id, channel_id, false).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_public_destinations_and_credentials() {
        for raw in [
            "http://127.1/",
            "http://10.0.0.1/",
            "http://169.254.169.254/",
            "http://100.64.0.1/",
            "http://[::ffff:127.0.0.1]/",
            "http://[fc00::1]/",
            "http://[2002:7f00:1::1]/",
            "ftp://example.com/",
            "https://user:password@example.com/",
        ] {
            assert!(validate_url(&Url::parse(raw).unwrap()).is_none(), "{raw}");
        }
        for raw in ["http://93.184.216.34/", "https://[2606:4700::1111]/"] {
            assert!(validate_url(&Url::parse(raw).unwrap()).is_some(), "{raw}");
        }
    }

    #[test]
    fn decodes_open_graph_and_resolves_media_relative_to_the_page() {
        let base = Url::parse("https://example.com/page/index.html").unwrap();
        let metadata = open_graph(
            "https://example.com/page/index.html",
            &base,
            "text/html",
            r#"<title>Fallback</title>
               <meta content="A &amp; B" property="og:title">
               <meta name="description" content="Description">
               <meta property="og:image" content="preview.jpg">
               <meta property="og:image" content="http://127.0.0.1/private.png">
               <link href="/site.ico" rel="icon">"#,
        );
        assert_eq!(metadata["title"], "A & B");
        assert_eq!(metadata["description"], "Description");
        assert_eq!(
            metadata["images"],
            json!(["https://example.com/page/preview.jpg"])
        );
        assert_eq!(
            metadata["favicons"],
            json!(["https://example.com/site.ico"])
        );
    }
}
