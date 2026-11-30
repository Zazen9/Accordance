//! Sign in: server address, identity and password, then the handshake and `joinServer`.

use crate::Connection;
use accordance_api::{ServerUrl, Session};
use dioxus::prelude::*;
use std::rc::Rc;

/// the local dev server, as in `tools/dev-server.env.example`
const DEFAULT_ADDRESS: &str = "http://127.0.0.1:4995";

async fn connect(address: &str, identity: &str, password: &str) -> Result<Connection, String> {
    let server = ServerUrl::parse(address)?;
    let token = accordance_api::login(&server, identity, password)
        .await
        .map_err(|error| error.to_string())?;
    let session = Session::connect(&server, &token)
        .await
        .map_err(|error| format!("could not connect: {error}"))?;
    let handshake = session
        .handshake()
        .await
        .map_err(|error| error.to_string())?;

    if handshake.has_password {
        return Err("password-protected servers are not supported yet".into());
    }

    let joined = session
        .join_server(&handshake.handshake_hash, None)
        .await
        .map_err(|error| error.to_string())?;

    Ok(Connection {
        session,
        server: Rc::new(joined),
    })
}

#[component]
pub fn Login(notice: Option<String>, on_connected: EventHandler<Connection>) -> Element {
    let mut address = use_signal(|| DEFAULT_ADDRESS.to_owned());
    let mut identity = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let submit = move |event: FormEvent| {
        event.prevent_default();

        if busy() {
            return;
        }

        busy.set(true);
        error.set(None);

        spawn(async move {
            match connect(&address(), &identity(), &password()).await {
                Ok(connection) => on_connected.call(connection),
                Err(message) => error.set(Some(message)),
            }

            busy.set(false);
        });
    };

    let message = error().or(notice);

    rsx! {
        main { class: "login",
            form { class: "card", onsubmit: submit,
                h1 { "Accordance" }
                label {
                    "Server"
                    input {
                        r#type: "url",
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
                    }
                }
                if let Some(message) = message {
                    p { class: "error", "{message}" }
                }
                button { r#type: "submit", disabled: busy(),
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
