//! Browser credentials for attachments. The cookie has its own signing key and
//! a narrower lifetime and path than an Accordance API token.
use super::{json_error, login};
use crate::{auth, queries, state::AppState};
use axum::{
    Extension, Form,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use std::fmt::Display;

const COOKIE: &str = "accordance_attachments";
const LIFETIME: i64 = 3600;

#[derive(Clone, Copy)]
pub(super) struct Secure(pub bool);

fn signing_key(state: &AppState) -> String {
    format!("attachment-session:{}", state.secret)
}

fn internal(error: impl Display) -> Response {
    tracing::error!("attachment session: {error}");
    json_error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
}

fn set_cookie(
    mut response: Response,
    value: &str,
    age: i64,
    secure: Option<Extension<Secure>>,
) -> Response {
    let secure = if secure.is_some_and(|Extension(secure)| secure.0) {
        "; Secure"
    } else {
        ""
    };
    let cookie =
        format!("{COOKIE}={value}; Path=/public/; HttpOnly; SameSite=Lax; Max-Age={age}{secure}");
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(&cookie).expect("ASCII cookie"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

fn issue(
    state: &AppState,
    user: &queries::User,
    response: Response,
    secure: Option<Extension<Secure>>,
) -> Response {
    match auth::sign_token_for(&signing_key(state), user.id, user.token_version, LIFETIME) {
        Ok(token) => set_cookie(response, &token, LIFETIME, secure),
        Err(_) => json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not establish attachment session",
        ),
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

pub(crate) async fn viewer(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<queries::User>, sqlx::Error> {
    if let Some(token) = bearer(headers) {
        return queries::get_user_by_token(state, token).await;
    }
    let claims = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .and_then(|(_, token)| auth::verify_token(&signing_key(state), token));
    match claims {
        Some(claims) => queries::get_user_by_claims(state, claims).await,
        None => Ok(None),
    }
}

pub(super) async fn exchange(
    State(state): State<AppState>,
    secure: Option<Extension<Secure>>,
    headers: HeaderMap,
) -> Response {
    let Some(token) = bearer(&headers) else {
        return json_error(StatusCode::UNAUTHORIZED, "Sign in required");
    };
    match queries::get_user_by_token(&state, token).await {
        Ok(Some(user)) => issue(
            &state,
            &user,
            StatusCode::NO_CONTENT.into_response(),
            secure,
        ),
        Ok(None) => json_error(StatusCode::UNAUTHORIZED, "Sign in required"),
        Err(error) => internal(error),
    }
}

pub(super) async fn clear(secure: Option<Extension<Secure>>) -> Response {
    set_cookie(StatusCode::NO_CONTENT.into_response(), "", 0, secure)
}

fn file_path(name: &str) -> String {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    format!("/public/{}", utf8_percent_encode(name, NON_ALPHANUMERIC))
}

pub(crate) fn prompt(name: &str, failed: bool) -> Response {
    let action = file_path(name);
    let message = if failed {
        "<p>Sign-in failed. Check your credentials.</p>"
    } else {
        ""
    };
    (
        StatusCode::UNAUTHORIZED,
        [
            (header::CACHE_CONTROL, "private, no-store"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'"),
        ],
        Html(format!(r#"<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1"><title>Accordance file sign-in</title>
<h1>Sign in to open this file</h1>{message}<form method="post" action="{action}">
<p><label>Username or email <input name="identity" autocomplete="username" required></label></p>
<p><label>Password <input type="password" name="password" autocomplete="current-password" required></label></p>
<button>Sign in</button></form></html>"#)),
    ).into_response()
}

#[derive(Deserialize)]
pub(super) struct Credentials {
    identity: String,
    password: String,
}

pub(super) async fn login(
    State(state): State<AppState>,
    Path(name): Path<String>,
    secure: Option<Extension<Secure>>,
    ip: Option<Extension<login::LoginIp>>,
    headers: HeaderMap,
    Form(credentials): Form<Credentials>,
) -> Response {
    let same_origin = match headers.get("sec-fetch-site") {
        Some(site) => site == "same-origin",
        None => {
            let scheme = if secure.as_ref().is_some_and(|Extension(secure)| secure.0) {
                "https"
            } else {
                "http"
            };
            headers
                .get(header::HOST)
                .and_then(|host| host.to_str().ok())
                .is_some_and(|host| {
                    headers
                        .get(header::ORIGIN)
                        .is_some_and(|origin| origin == format!("{scheme}://{host}").as_str())
                })
        }
    };
    if name.contains('/')
        || name.contains('\\')
        || matches!(name.as_str(), "." | "..")
        || !same_origin
    {
        return json_error(StatusCode::FORBIDDEN, "Open the file link to sign in");
    }
    let identity = credentials.identity.trim();
    if identity.is_empty()
        || identity.len() > 254
        || !(4..=128).contains(&credentials.password.chars().count())
    {
        return prompt(&name, true);
    }
    let token = match login::sign_in(
        &state,
        identity,
        &credentials.password,
        None,
        None,
        ip.map(|Extension(ip)| ip.0),
        false,
    )
    .await
    {
        Ok(Ok(token)) => token,
        Ok(Err(_)) => return prompt(&name, true),
        Err(error) => return internal(error),
    };
    match queries::get_user_by_token(&state, &token).await {
        Ok(Some(user)) => issue(
            &state,
            &user,
            Redirect::to(&file_path(&name)).into_response(),
            secure,
        ),
        Ok(None) => prompt(&name, true),
        Err(error) => internal(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;

    const FILE: &str = "/public/session-test.txt";

    async fn download(
        router: &Router,
        uri: &str,
        credential: Option<(header::HeaderName, &str)>,
        range: bool,
    ) -> Response {
        let mut request = Request::get(uri);
        if let Some((header, value)) = credential {
            request = request.header(header, value);
        }
        if range {
            request = request.header(header::RANGE, "bytes=0-3");
        }
        router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn attachment_bytes_require_a_current_session_and_dm_access() {
        use hmac::{Hmac, Mac};

        let state = crate::state::test_state().await;
        sqlx::raw_sql(
            "UPDATE settings SET direct_messages_enabled = 1;
             INSERT INTO users (id, identity, name, password, created_at, last_login_at)
             VALUES (10, 'writer', 'Writer', 'unused', 0, 0),
                    (11, 'recipient', 'Recipient', 'unused', 0, 0),
                    (12, 'outsider', 'Outsider', 'unused', 0, 0);
             INSERT INTO user_roles (user_id, role_id, created_at) VALUES (12, 1, 0);
             INSERT INTO channels (id, name, type, created_at, private, is_dm_channel, position)
             VALUES (50, 'Fixture DM', 'TEXT', 0, 1, 1, 0);
             INSERT INTO direct_messages (channel_id, user_one_id, user_two_id, created_at)
             VALUES (50, 10, 11, 0);
             INSERT INTO messages (id, user_id, channel_id, content, created_at)
             VALUES (50, 10, 50, 'Private attachment', 0);
             INSERT INTO files (id, name, original_name, md5, user_id, size, mime_type, extension, created_at)
             VALUES (50, 'session-test.txt', 'session-test.txt', 'fixture', 10, 12, 'text/plain', 'txt', 0);
             INSERT INTO message_files (message_id, file_id, created_at) VALUES (50, 50, 0);
             UPDATE users SET avatar_id = 50 WHERE id = 10;",
        ).execute(&state.pool).await.unwrap();
        tokio::fs::create_dir_all(&state.paths.public)
            .await
            .unwrap();
        tokio::fs::write(state.paths.public.join("session-test.txt"), "fixture-data")
            .await
            .unwrap();

        let router = crate::http::router(state.clone());
        let unauthenticated = download(&router, FILE, None, true).await;
        assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            unauthenticated.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
        let body = to_bytes(unauthenticated.into_body(), 8192).await.unwrap();
        assert!(!body.windows(12).any(|bytes| bytes == b"fixture-data"));

        let expiry = crate::db::now_millis() + 60_000;
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(state.secret.as_bytes()).unwrap();
        mac.update(format!("message-attachment:50:{expiry}").as_bytes());
        let legacy = format!(
            "{FILE}?accessToken={}&expires={expiry}",
            hex::encode(mac.finalize().into_bytes())
        );
        assert_eq!(
            download(&router, &legacy, None, false).await.status(),
            StatusCode::UNAUTHORIZED
        );

        let owner = format!("Bearer {}", auth::sign_token(&state.secret, 12, 0).unwrap());
        assert_eq!(
            download(&router, FILE, Some((header::AUTHORIZATION, &owner)), false)
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        let recipient = format!("Bearer {}", auth::sign_token(&state.secret, 11, 0).unwrap());

        let response = router
            .clone()
            .oneshot(
                Request::post("/attachment-session")
                    .header(header::AUTHORIZATION, &recipient)
                    .extension(Secure(true))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        for attribute in ["HttpOnly", "Secure", "SameSite=Lax", "Path=/public/"] {
            assert!(set_cookie.contains(attribute));
        }
        let cookie = set_cookie.split(';').next().unwrap();
        let cookie_token = cookie.split_once('=').unwrap().1;
        assert!(
            queries::get_user_by_token(&state, cookie_token)
                .await
                .unwrap()
                .is_none()
        );

        let partial = download(&router, FILE, Some((header::COOKIE, cookie)), true).await;
        assert_eq!(partial.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            to_bytes(partial.into_body(), 16).await.unwrap().as_ref(),
            b"fixt"
        );
        assert_eq!(
            download(
                &router,
                FILE,
                Some((header::AUTHORIZATION, &recipient)),
                false
            )
            .await
            .status(),
            StatusCode::OK
        );

        sqlx::query("UPDATE users SET token_version = 1 WHERE id = 11")
            .execute(&state.pool)
            .await
            .unwrap();
        assert_eq!(
            download(&router, FILE, Some((header::COOKIE, cookie)), false)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            download(
                &router,
                FILE,
                Some((header::AUTHORIZATION, &recipient)),
                false
            )
            .await
            .status(),
            StatusCode::UNAUTHORIZED
        );

        let expired = auth::sign_token_for(&signing_key(&state), 11, 1, -60).unwrap();
        let expired = format!("{COOKIE}={expired}");
        assert_eq!(
            download(&router, FILE, Some((header::COOKIE, &expired)), false)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );

        tokio::fs::remove_dir_all(&state.paths.public)
            .await
            .unwrap();
    }
}
