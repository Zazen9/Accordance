//! Sign in: server address, identity and password, then the handshake and `joinServer`.

use crate::{Connection, saved_sign_in::SavedServer, server_picker::ServerChoices};
use accordance_api::{ServerUrl, Session};
use dioxus::prelude::*;
use std::rc::Rc;

/// the local dev server, as in `tools/dev-server.env.example`
const DEFAULT_ADDRESS: &str = "http://127.0.0.1:4995";

fn default_address() -> String {
    // a desktop build started against another server, such as a local test backend
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(address) = std::env::var("ACCORDANCE_SERVER")
        && !address.is_empty()
    {
        return address;
    }

    // a release web build is served by the Accordance server itself, at `/` (or
    // `/rust/` beside the React client), so its own address is the server's. A debug
    // build runs under `dx serve`, whose address is not a server
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window() {
        let location = window.location();
        let served_by_server = !cfg!(debug_assertions)
            || location
                .pathname()
                .is_ok_and(|path| path.starts_with("/rust/"));
        if served_by_server && let Ok(origin) = location.origin() {
            return origin;
        }
    }
    DEFAULT_ADDRESS.to_owned()
}

/// where an invite link's code waits until a sign-in succeeds, in the browser's storage
/// for this server's address (`localStorage` is kept per site)
#[cfg(target_arch = "wasm32")]
const INVITE_KEY: &str = "accordance.invite";

/// the invite to sign up with: an invite link's `?invite=` code, kept in the browser's
/// storage so it still applies after a reload or a later visit, or one kept earlier
fn remembered_invite() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let window = web_sys::window();
        let storage = window
            .as_ref()
            .and_then(|window| window.local_storage().ok().flatten());
        let from_link = window
            .and_then(|window| window.location().search().ok())
            .and_then(|search| {
                search
                    .trim_start_matches('?')
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("invite="))
                    .map(|code| {
                        code.chars()
                            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                            .take(64)
                            .collect::<String>()
                    })
            })
            .filter(|code| !code.is_empty());

        if let Some(code) = from_link {
            if let Some(storage) = &storage {
                let _ = storage.set_item(INVITE_KEY, &code);
            }
            return code;
        }
        if let Some(code) = storage.and_then(|storage| storage.get_item(INVITE_KEY).ok().flatten())
        {
            return code;
        }
    }
    String::new()
}

/// after a sign-in succeeds the invite has done its job (or was not needed)
fn forget_invite() {
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) =
        web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    {
        let _ = storage.remove_item(INVITE_KEY);
    }
}

/// what a failed join means for the saved sign-in
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// the server said the token itself is no good: forget it and sign in again
    Rejected,
    /// the server said no for another reason: keep the token, but do not retry
    Denied,
    /// a network or server problem: keep the token and retry
    Temporary,
}

pub struct JoinError {
    pub message: String,
    pub failure: Failure,
}

/// goes by the step and reason the server sends, never by the message text. A server too
/// old to send them never costs the user their sign-in
fn failure(error: &accordance_api::Error) -> Failure {
    use accordance_api::Error;

    match error {
        Error::Startup(shape) | Error::Server(shape) => match shape.reason() {
            Some("credentials_rejected") => Failure::Rejected,
            Some("credentials_missing" | "malformed_params") => Failure::Denied,
            _ if shape.code_name() == Some("FORBIDDEN") => Failure::Denied,
            _ => Failure::Temporary,
        },
        _ => Failure::Temporary,
    }
}

impl From<accordance_api::Error> for JoinError {
    fn from(error: accordance_api::Error) -> Self {
        Self {
            failure: failure(&error),
            message: error.to_string(),
        }
    }
}

/// the handshake and `joinServer` on a fresh connection, at sign in and on reconnect
pub async fn join(session: Session) -> Result<Connection, JoinError> {
    let handshake = session.handshake().await?;

    if handshake.has_password {
        return Err(JoinError {
            message: "password-protected servers are not supported yet".into(),
            failure: Failure::Denied,
        });
    }

    let joined = session.join_server(&handshake.handshake_hash, None).await?;

    Ok(Connection {
        session,
        server: Rc::new(joined),
        server_version: handshake.server_version.into(),
    })
}

/// signs in again with a saved token, at launch
pub async fn resume(saved: &crate::saved_sign_in::SavedSignIn) -> Result<Connection, JoinError> {
    let server = ServerUrl::parse(&saved.address).map_err(|message| JoinError {
        message,
        failure: Failure::Denied,
    })?;
    let session = Session::connect(&server, &saved.token).await?;

    join(session).await
}

/// renews the token (`users.renewToken`) and saves it with the address, after every
/// sign-in and reconnect. A server without renewal keeps the token it has, which then
/// lasts until it expires
pub async fn remember(session: Session) {
    // saved before the renewal too, so switching servers meanwhile keeps the sign-in
    save_token(&session, session.token().to_string()).await;

    let token = match session.renew_token().await {
        Ok(token) => token,
        Err(error) => {
            eprintln!("token not renewed: {error}");
            session.token()
        }
    };

    save_token(&session, token.to_string()).await;
}

async fn save_token(session: &Session, token: String) {
    crate::saved_sign_in::save(crate::saved_sign_in::SavedSignIn {
        address: session.server().as_str().to_owned(),
        token,
    })
    .await;
}

async fn connect(
    address: &str,
    identity: &str,
    password: &str,
    invite: &str,
    display_name: &str,
) -> Result<Connection, String> {
    let server = ServerUrl::parse(address)?;
    let token = accordance_api::login_with_display_name(
        &server,
        identity,
        password,
        Some(invite),
        Some(display_name),
    )
    .await
    .map_err(|error| error.to_string())?;
    let session = Session::connect(&server, &token)
        .await
        .map_err(|error| format!("could not connect: {error}"))?;

    join(session).await.map_err(|error| error.message)
}

fn needs_display_name(username: &str) -> bool {
    let username = username.trim();
    username.contains('@') || username.encode_utf16().count() > 24
}

#[component]
pub fn Login(
    notice: Option<String>,
    /// the server to sign in to; `None` is the default one
    initial_address: Option<String>,
    /// servers to go to instead
    saved: Vec<SavedServer>,
    on_open: EventHandler<String>,
    on_connected: EventHandler<Connection>,
) -> Element {
    let mut address = use_signal(|| initial_address.unwrap_or_else(default_address));
    let server_preview = crate::brand::use_server_preview(address);
    let mut identity = use_signal(String::new);
    let mut display_name = use_signal(String::new);
    let mut password = use_signal(String::new);
    // an invite link (`/?invite=CODE`) signs up: its code is remembered until a sign-in
    // succeeds and sent with every attempt. There is no field for it, so the site without
    // a link is a plain sign-in (the user's call)
    let invite = use_signal(remembered_invite);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    // a click or Enter rather than the form's submit event: Blitz (the desktop renderer)
    // turns a submit into an HTML form navigation and never tells the app
    let mut submit = move || {
        if busy() {
            return;
        }

        busy.set(true);
        error.set(None);

        spawn(async move {
            let username = identity();
            let public_name = if needs_display_name(&username) {
                display_name()
            } else {
                String::new()
            };
            match connect(&address(), &username, &password(), &invite(), &public_name).await {
                Ok(connection) => {
                    forget_invite();
                    on_connected.call(connection);
                }
                Err(message) => error.set(Some(message)),
            }

            busy.set(false);
        });
    };

    let message = error().or(notice);

    rsx! {
        main { class: "login",
            div {
                class: "card",
                role: "form",
                onkeydown: move |event| {
                    if event.key() == Key::Enter {
                        submit();
                    }
                },
                {
                    let preview = server_preview.read().clone();
                    let title = preview.as_ref().map(|b| b.name.clone()).unwrap_or_else(|| "Accordance".into());
                    let logo = preview.and_then(|b| b.logo_url);
                    rsx! {
                        div { class: "brand",
                            crate::brand::ServerEmblem { logo_url: logo, size: 56 }
                            h1 { "{title}" }
                        }
                    }
                }
                label {
                    span { class: "field-label", "Server" }
                    input {
                        // text with a URL keyboard: Blitz (the desktop renderer) does
                        // not size `type="url"` inputs and draws the text outside them
                        r#type: "text",
                        inputmode: "url",
                        autocapitalize: "off",
                        spellcheck: "false",
                        value: "{address}",
                        oninput: move |event| address.set(event.value()),
                    }
                }
                label {
                    span { class: "field-label", "Username or email" }
                    input {
                        autocomplete: "username",
                        value: "{identity}",
                        oninput: move |event| identity.set(event.value()),
                    }
                }
                if needs_display_name(&identity()) {
                    label {
                        span { class: "field-label", "Display name (new accounts)" }
                        input {
                            maxlength: "24",
                            value: "{display_name}",
                            oninput: move |event| display_name.set(event.value()),
                        }
                    }
                }
                label {
                    span { class: "field-label", "Password" }
                    input {
                        r#type: "password",
                        autocomplete: "current-password",
                        value: "{password}",
                        oninput: move |event| password.set(event.value()),
                        onkeydown: block_password_copy,
                    }
                }
                if ServerUrl::parse(&address()).is_ok_and(|server| server.unencrypted()) {
                    p { class: "warning", "Unencrypted connection: fine on your own network, never over the internet." }
                }
                if let Some(message) = message {
                    p { class: "error", "{message}" }
                }
                button {
                    r#type: "button",
                    class: "primary",
                    disabled: busy(),
                    onclick: move |_| submit(),
                    if busy() {
                        "Signing in…"
                    } else {
                        "Sign in"
                    }
                }
                ServerChoices { servers: saved, on_open }
            }
        }
    }
}

/// cancels copy and cut (Ctrl or Cmd with C or X) in a password field. Browsers refuse
/// these already; Blitz, the native desktop renderer, would put the selected password on
/// the clipboard. Its key handling runs after the app's and is skipped when the event is
/// cancelled. Paste stays allowed, for password managers
pub(crate) fn block_password_copy(event: KeyboardEvent) {
    let modifiers = event.modifiers();
    let command = modifiers.ctrl() || modifiers.meta();
    let copies = matches!(
        event.key(),
        Key::Character(ref c) if c.eq_ignore_ascii_case("c") || c.eq_ignore_ascii_case("x")
    );

    if command && copies {
        event.prevent_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accordance_api::{Error, ErrorShape};

    fn shape(data: serde_json::Value) -> ErrorShape {
        ErrorShape {
            message: "Invalid authentication token".into(),
            code: 0,
            data,
        }
    }

    #[test]
    fn only_a_rejected_token_ends_the_saved_sign_in() {
        let of = |code: &str, reason: Option<&str>| {
            let data = serde_json::json!({ "code": code, "reason": reason });
            failure(&Error::Server(shape(data)))
        };

        assert_eq!(
            of("UNAUTHORIZED", Some("credentials_rejected")),
            Failure::Rejected
        );
        assert_eq!(
            of("UNAUTHORIZED", Some("credentials_missing")),
            Failure::Denied
        );
        assert_eq!(of("BAD_REQUEST", Some("malformed_params")), Failure::Denied);
        assert_eq!(of("FORBIDDEN", None), Failure::Denied);
        assert_eq!(
            of("INTERNAL_SERVER_ERROR", Some("backend_failure")),
            Failure::Temporary
        );
        assert_eq!(
            of("CLIENT_CLOSED_REQUEST", Some("connection_closed")),
            Failure::Temporary
        );
        // an older server's "Connection closed"
        assert_eq!(of("UNAUTHORIZED", None), Failure::Temporary);

        let closed = Error::Closed {
            code: 1006,
            reason: String::new(),
        };
        assert_eq!(failure(&closed), Failure::Temporary);
        assert_eq!(
            failure(&Error::Connect("refused".into())),
            Failure::Temporary
        );
        assert_eq!(
            failure(&Error::Startup(shape(
                serde_json::json!({ "stage": "startup", "reason": "credentials_rejected" })
            ))),
            Failure::Rejected
        );
    }
}
