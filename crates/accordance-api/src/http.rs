//! HTTP login and the reference server's temporary attachment upload.
//!
//! The server answers `200 { success, token }`, `400 { errors: { field: message } }` for
//! bad credentials or validation, and `429 { error }` when rate limited or locked out.
//! An unknown identity is registered on the spot while the server allows new users.

use crate::{ServerUrl, types::ServerInfo};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    /// a user facing message from the server, such as "Invalid credentials"
    #[error("{0}")]
    Rejected(String),
    #[error("could not reach the server: {0}")]
    Network(String),
    #[error("unexpected answer from the server ({status})")]
    Unexpected { status: u16 },
}

#[derive(Deserialize)]
struct Success {
    token: String,
}

#[derive(Deserialize)]
struct Failure {
    #[serde(default)]
    errors: BTreeMap<String, String>,
    #[serde(default)]
    error: Option<String>,
}

fn read_failure(status: u16, body: &str) -> LoginError {
    let Ok(failure) = serde_json::from_str::<Failure>(body) else {
        return LoginError::Unexpected { status };
    };

    if let Some(message) = failure.error {
        return LoginError::Rejected(message);
    }

    match failure.errors.into_values().next() {
        Some(message) => LoginError::Rejected(message),
        None => LoginError::Unexpected { status },
    }
}

fn read_answer(status: u16, body: &str) -> Result<String, LoginError> {
    if status == 200 {
        return serde_json::from_str::<Success>(body)
            .map(|success| success.token)
            .map_err(|_| LoginError::Unexpected { status });
    }

    Err(read_failure(status, body))
}

/// signs in with identity and password and returns the session token
pub async fn login(
    server: &ServerUrl,
    identity: &str,
    password: &str,
) -> Result<String, LoginError> {
    login_with_invite(server, identity, password, None).await
}

/// `login`, registering with an invite code when the identity is new
pub async fn login_with_invite(
    server: &ServerUrl,
    identity: &str,
    password: &str,
    invite: Option<&str>,
) -> Result<String, LoginError> {
    login_with_display_name(server, identity, password, invite, None).await
}

/// Signs in, or registers with an explicit public name if supplied.
pub async fn login_with_display_name(
    server: &ServerUrl,
    identity: &str,
    password: &str,
    invite: Option<&str>,
    display_name: Option<&str>,
) -> Result<String, LoginError> {
    let mut body = json!({ "identity": identity, "password": password });
    if let Some(invite) = invite.map(str::trim).filter(|code| !code.is_empty()) {
        body["invite"] = json!(invite);
    }
    if let Some(name) = display_name.map(str::trim).filter(|name| !name.is_empty()) {
        body["displayName"] = json!(name);
    }
    let (status, text) = post_json(&server.http("/login"), &body).await?;

    read_answer(status, &text)
}

#[cfg(not(target_arch = "wasm32"))]
async fn post_json(url: &str, body: &Value) -> Result<(u16, String), LoginError> {
    let response = reqwest::Client::new()
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;

    Ok((status, text))
}

/// `GET /info`, before signing in: the server's name, description and logo
pub async fn server_info(server: &ServerUrl) -> Result<ServerInfo, LoginError> {
    let (status, body) = get_text(&server.http("/info")).await?;

    if status != 200 {
        return Err(LoginError::Unexpected { status });
    }

    serde_json::from_str(&body).map_err(|_| LoginError::Unexpected { status })
}

#[cfg(not(target_arch = "wasm32"))]
async fn get_text(url: &str) -> Result<(u16, String), LoginError> {
    let response = reqwest::get(url)
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    let status = response.status().as_u16();
    let text = response
        .text()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;

    Ok((status, text))
}

#[cfg(target_arch = "wasm32")]
async fn get_text(url: &str) -> Result<(u16, String), LoginError> {
    let response = gloo_net::http::Request::get(url)
        .send()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;

    Ok((status, text))
}

pub(crate) async fn upload(
    server: &ServerUrl,
    token: &str,
    encoded_name: &str,
    bytes: Vec<u8>,
) -> Result<String, LoginError> {
    let (status, body) = post_upload(&server.http("/upload"), token, encoded_name, bytes).await?;
    if status != 200 {
        return Err(read_failure(status, &body));
    }

    #[derive(Deserialize)]
    struct Uploaded {
        id: String,
    }

    serde_json::from_str::<Uploaded>(&body)
        .map(|file| file.id)
        .map_err(|_| LoginError::Unexpected { status })
}

#[cfg(not(target_arch = "wasm32"))]
async fn post_upload(
    url: &str,
    token: &str,
    name: &str,
    bytes: Vec<u8>,
) -> Result<(u16, String), LoginError> {
    let response = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| LoginError::Network(error.to_string()))?
        .post(url)
        .header("content-type", "application/octet-stream")
        .header("x-file-name", name)
        .header("x-token", token)
        .body(bytes)
        .send()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .text()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    Ok((status, body))
}

#[cfg(target_arch = "wasm32")]
async fn post_upload(
    url: &str,
    token: &str,
    name: &str,
    bytes: Vec<u8>,
) -> Result<(u16, String), LoginError> {
    let response = gloo_net::http::Request::post(url)
        .redirect(web_sys::RequestRedirect::Error)
        .header("content-type", "application/octet-stream")
        .header("x-file-name", name)
        .header("x-token", token)
        .body(bytes)
        .map_err(|error| LoginError::Network(error.to_string()))?
        .send()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    Ok((status, body))
}

#[cfg(target_arch = "wasm32")]
async fn post_json(url: &str, body: &Value) -> Result<(u16, String), LoginError> {
    let response = gloo_net::http::Request::post(url)
        .json(body)
        .map_err(|error| LoginError::Network(error.to_string()))?
        .send()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;

    Ok((status, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_token() {
        assert_eq!(
            read_answer(200, r#"{"success":true,"token":"abc"}"#).unwrap(),
            "abc"
        );
    }

    #[test]
    fn reads_field_and_rate_limit_errors() {
        let rejected = read_answer(400, r#"{"errors":{"identity":"Invalid credentials"}}"#);
        let limited = read_answer(
            429,
            r#"{"error":"Too many login attempts. Please try again shortly."}"#,
        );

        assert_eq!(rejected.unwrap_err().to_string(), "Invalid credentials");
        assert_eq!(
            limited.unwrap_err().to_string(),
            "Too many login attempts. Please try again shortly."
        );
    }

    #[test]
    fn reports_an_unreadable_answer() {
        assert!(matches!(
            read_answer(502, "<html>"),
            Err(LoginError::Unexpected { status: 502 })
        ));
    }
}

#[cfg(target_arch = "wasm32")]
pub async fn attachment_browser_session(url: &str, token: Option<&str>) -> Result<(), LoginError> {
    use gloo_net::http::Request;
    let request = match token {
        Some(token) => Request::post(url).header("Authorization", &format!("Bearer {token}")),
        None => Request::delete(url),
    };
    let response = request
        .redirect(web_sys::RequestRedirect::Error)
        .send()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    if response.ok() {
        Ok(())
    } else {
        Err(LoginError::Unexpected {
            status: response.status(),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn attachment_preview(url: &str, token: &str) -> Result<String, LoginError> {
    use base64::{Engine, engine::general_purpose::STANDARD};

    const LIMIT: usize = 10 * 1024 * 1024;
    let network = |error: reqwest::Error| LoginError::Network(error.without_url().to_string());
    let mut response = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(network)?
        .get(url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(network)?;
    if !response.status().is_success() {
        return Err(LoginError::Unexpected {
            status: response.status().as_u16(),
        });
    }
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|mime| mime.to_str().ok())
        .unwrap_or_default();
    let mime = match mime {
        "image/png" => "image/png",
        "image/jpeg" => "image/jpeg",
        "image/gif" => "image/gif",
        "image/webp" => "image/webp",
        "image/avif" => "image/avif",
        "video/mp4" => "video/mp4",
        "video/webm" => "video/webm",
        _ => {
            return Err(LoginError::Rejected(
                "This attachment format cannot be previewed.".into(),
            ));
        }
    };
    let too_large = || {
        LoginError::Rejected(
            "This attachment is too large to preview. Open it in your browser.".into(),
        )
    };
    if response
        .content_length()
        .is_some_and(|size| size > LIMIT as u64)
    {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if chunk.len() > LIMIT - bytes.len() {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}
