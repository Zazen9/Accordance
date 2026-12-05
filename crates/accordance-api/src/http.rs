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
    #[error("the server redirected sign-in. Enter the final HTTPS server address and try again.")]
    Redirected,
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

fn reject_login_redirect(status: u16) -> Result<(), LoginError> {
    if (300..400).contains(&status) {
        return Err(LoginError::Redirected);
    }
    Ok(())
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
    let network = |error: reqwest::Error| LoginError::Network(error.without_url().to_string());
    let response = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(network)?
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(network)?;
    let status = response.status().as_u16();
    reject_login_redirect(status)?;
    let text = response.text().await.map_err(network)?;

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
        // Manual mode blocks replay and lets Fetch identify an opaque redirect.
        .redirect(web_sys::RequestRedirect::Manual)
        .json(body)
        .map_err(|error| LoginError::Network(error.to_string()))?
        .send()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    let status = response.status();
    if response.type_() == web_sys::ResponseType::Opaqueredirect {
        return Err(LoginError::Redirected);
    }
    reject_login_redirect(status)?;
    let text = response
        .text()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;

    Ok((status, text))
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
async fn attachment_response(
    url: &str,
    token: &str,
    preview: bool,
) -> Result<reqwest::Response, LoginError> {
    let network = |error: reqwest::Error| LoginError::Network(error.without_url().to_string());
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(15))
        .read_timeout(std::time::Duration::from_secs(30));
    let client = if preview {
        client.timeout(std::time::Duration::from_secs(30))
    } else {
        client
    };
    let response = client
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
    Ok(response)
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn download_attachment(
    url: &str,
    token: &str,
    path: std::path::PathBuf,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(), LoginError> {
    use tokio::io::AsyncWriteExt;

    let mut response = attachment_response(url, token, false).await?;
    let total = response.content_length();
    let directory = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_owned();
    let io_error =
        |error: std::io::Error| LoginError::Rejected(format!("Could not save attachment: {error}"));
    let join_error = |error: tokio::task::JoinError| LoginError::Rejected(error.to_string());
    let temp = tokio::task::spawn_blocking(move || tempfile::NamedTempFile::new_in(directory))
        .await
        .map_err(join_error)?
        .map_err(io_error)?;
    let (file, temp_path) = temp.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let mut received = 0_u64;
    progress(0, total);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| LoginError::Network(error.without_url().to_string()))?
    {
        file.write_all(&chunk).await.map_err(io_error)?;
        received += chunk.len() as u64;
        progress(received, total);
    }
    file.flush().await.map_err(io_error)?;
    drop(file);
    tokio::task::spawn_blocking(move || temp_path.persist(path))
        .await
        .map_err(join_error)?
        .map_err(|error| io_error(error.error))
}

#[cfg(target_arch = "wasm32")]
pub async fn download_attachment(url: &str, token: &str) -> Result<web_sys::Blob, LoginError> {
    struct AbortOnDrop(web_sys::AbortController);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let abort = AbortOnDrop(
        web_sys::AbortController::new()
            .map_err(|_| LoginError::Rejected("Could not start download.".into()))?,
    );
    let response = gloo_net::http::Request::get(url)
        .abort_signal(Some(&abort.0.signal()))
        .header("Authorization", &format!("Bearer {token}"))
        .redirect(web_sys::RequestRedirect::Error)
        .send()
        .await
        .map_err(|error| LoginError::Network(error.to_string()))?;
    if !response.ok() {
        return Err(LoginError::Unexpected {
            status: response.status(),
        });
    }
    let response = web_sys::Response::from(response);
    let blob = response
        .blob()
        .map_err(|_| LoginError::Rejected("Could not read attachment.".into()))?;
    wasm_bindgen_futures::JsFuture::from(blob)
        .await
        .map(web_sys::Blob::from)
        .map_err(|_| LoginError::Rejected("Could not read attachment.".into()))
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn attachment_preview(
    url: &str,
    token: &str,
    limit: usize,
) -> Result<String, LoginError> {
    use base64::{Engine, engine::general_purpose::STANDARD};

    let network = |error: reqwest::Error| LoginError::Network(error.without_url().to_string());
    let mut response = attachment_response(url, token, true).await?;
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
        .is_some_and(|size| size > limit as u64)
    {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if chunk.len() > limit - bytes.len() {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[tokio::test]
    async fn attachment_download_replaces_a_file_only_after_complete_authenticated_transfer() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/public/fixture", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for (length, body) in [(9, "short"), (8, "complete")] {
                let (mut connection, _) = listener.accept().unwrap();
                let mut headers = BufReader::new(&connection);
                let mut authenticated = false;
                loop {
                    let mut line = String::new();
                    let read = headers.read_line(&mut line).unwrap();
                    if read == 0 || line == "\r\n" {
                        break;
                    }
                    authenticated |= line
                        .trim()
                        .eq_ignore_ascii_case("authorization: Bearer fixture");
                }
                assert!(authenticated);
                write!(
                    connection,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("attachment.txt");
        std::fs::write(&target, "original").unwrap();
        let failed = download_attachment(&url, "fixture", target.clone(), |_, _| {}).await;
        assert!(failed.is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "original");
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);

        let mut progress = Vec::new();
        download_attachment(&url, "fixture", target.clone(), |bytes, total| {
            progress.push((bytes, total));
        })
        .await
        .unwrap();
        assert_eq!(progress.first(), Some(&(0, Some(8))));
        assert_eq!(progress.last(), Some(&(8, Some(8))));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "complete");
        server.join().unwrap();
    }

    #[test]
    fn rejects_login_redirects_before_reading_the_body() {
        for status in [301, 302, 303, 307, 308] {
            assert!(matches!(
                reject_login_redirect(status),
                Err(LoginError::Redirected)
            ));
        }
        assert!(reject_login_redirect(200).is_ok());
        assert!(reject_login_redirect(401).is_ok());
    }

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
