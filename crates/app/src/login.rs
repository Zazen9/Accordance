//! Sign in: server address, identity and password, then the handshake and `joinServer`.

use crate::Connection;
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

/// the server's answer to a wrong password, and to an unknown account on an invite-only
/// server (`GENERIC_LOGIN_ERROR`)
const INVALID_CREDENTIALS: &str = "Invalid credentials";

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

/// why joining failed, and whether retrying with the same token can help
pub struct JoinError {
    pub message: String,
    pub fatal: bool,
}

impl From<accordance_api::Error> for JoinError {
    fn from(error: accordance_api::Error) -> Self {
        // the token was refused or the account can no longer join, as the React client
        // treats UNAUTHORIZED and FORBIDDEN while reconnecting
        let fatal = matches!(
            &error,
            accordance_api::Error::Server(shape)
                if matches!(shape.code_name(), Some("UNAUTHORIZED" | "FORBIDDEN"))
        );

        Self {
            message: error.to_string(),
            fatal,
        }
    }
}

/// the handshake and `joinServer` on a fresh connection, at sign in and on reconnect
pub async fn join(session: Session) -> Result<Connection, JoinError> {
    let handshake = session.handshake().await?;

    if handshake.has_password {
        return Err(JoinError {
            message: "password-protected servers are not supported yet".into(),
            fatal: true,
        });
    }

    let joined = session.join_server(&handshake.handshake_hash, None).await?;

    Ok(Connection {
        session,
        server: Rc::new(joined),
    })
}

/// signs in again with a saved token, at launch. A refused token is `fatal`; an
/// unreachable server is not, so the saved sign-in is kept for a retry
pub async fn resume(saved: &crate::saved_sign_in::SavedSignIn) -> Result<Connection, JoinError> {
    let server = ServerUrl::parse(&saved.address).map_err(|message| JoinError {
        message,
        fatal: true,
    })?;
    let session = Session::connect(&server, &saved.token).await?;

    join(session).await
}

/// renews the token (`users.renewToken`) and saves it with the address, after every
/// sign-in and reconnect. A server without renewal keeps the token it has, which then
/// lasts until it expires
pub async fn remember(session: Session) {
    let token = match session.renew_token().await {
        Ok(token) => token,
        Err(error) => {
            eprintln!("token not renewed: {error}");
            session.token()
        }
    };

    crate::saved_sign_in::save(crate::saved_sign_in::SavedSignIn {
        address: session.server().as_str().to_owned(),
        token: token.to_string(),
    })
    .await;
}

async fn connect(
    address: &str,
    identity: &str,
    password: &str,
    invite: &str,
) -> Result<Connection, String> {
    let server = ServerUrl::parse(address)?;
    let token = accordance_api::login_with_invite(&server, identity, password, Some(invite))
        .await
        .map_err(|error| error.to_string())?;
    let session = Session::connect(&server, &token)
        .await
        .map_err(|error| format!("could not connect: {error}"))?;

    join(session).await.map_err(|error| error.message)
}

#[component]
pub fn Login(notice: Option<String>, on_connected: EventHandler<Connection>) -> Element {
    let mut address = use_signal(default_address);
    let server_preview = crate::brand::use_server_preview(address);
    let mut identity = use_signal(String::new);
    let mut password = use_signal(String::new);
    // sent with every attempt; an invite link (`/?invite=CODE`) fills it in quietly and it
    // is remembered until a sign-in succeeds (`remembered_invite`). The
    // field shows only after an invite-only server refused the sign-in: the server answers
    // a wrong password and an unknown account alike, so that is the only hint there is
    let mut invite = use_signal(remembered_invite);
    let mut show_invite = use_signal(|| false);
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
            match connect(&address(), &identity(), &password(), &invite()).await {
                Ok(connection) => {
                    forget_invite();
                    on_connected.call(connection);
                }
                Err(message) => {
                    let invite_only = server_preview
                        .peek()
                        .clone()
                        .flatten()
                        .is_some_and(|preview| preview.invite_only);
                    if invite_only && message == INVALID_CREDENTIALS {
                        show_invite.set(true);
                    }
                    error.set(Some(message));
                }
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
                    let preview = server_preview.read().clone().flatten();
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
                    "Server"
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
                    "Identity"
                    input {
                        autocomplete: "username",
                        value: "{identity}",
                        oninput: move |event| identity.set(event.value()),
                    }
                }
                label {
                    "Password"
                    input {
                        r#type: "password",
                        autocomplete: "current-password",
                        value: "{password}",
                        oninput: move |event| password.set(event.value()),
                        onkeydown: block_password_copy,
                    }
                }
                if show_invite() {
                    label {
                        "New here? Invite code"
                        input {
                            autocapitalize: "off",
                            spellcheck: "false",
                            value: "{invite}",
                            oninput: move |event| invite.set(event.value()),
                        }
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
            }
        }
    }
}

/// cancels copy and cut (Ctrl or Cmd with C or X) in a password field. Browsers refuse
/// these already; Blitz, the native desktop renderer, would put the selected password on
/// the clipboard. Its key handling runs after the app's and is skipped when the event is
/// cancelled. Paste stays allowed, for password managers
fn block_password_copy(event: KeyboardEvent) {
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
