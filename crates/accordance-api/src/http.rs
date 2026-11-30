//! `POST /login`, the only HTTP call the prototype makes.
//!
//! The server answers `200 { success, token }`, `400 { errors: { field: message } }` for
//! bad credentials or validation, and `429 { error }` when rate limited or locked out.
//! An unknown identity is registered on the spot while the server allows new users.

use crate::ServerUrl;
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
    let body = json!({ "identity": identity, "password": password });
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
