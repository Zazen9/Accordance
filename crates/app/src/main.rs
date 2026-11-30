//! Accordance in Dioxus, one codebase for the web and desktop. Prototype A: sign in to an
//! existing Accordance server, see its voice channels and who is in them, join and leave,
//! mute, and see who is speaking.
//!
//! `dx serve --platform web` or `dx serve --platform desktop` from `crates/app`.

mod login;
mod server;

use accordance_api::{Session, types::JoinedServer};
use dioxus::prelude::*;
use std::{rc::Rc, time::Duration};

const STYLE: Asset = asset!("/assets/main.css");

/// a signed-in server: the session and what `joinServer` returned
#[derive(Clone)]
pub struct Connection {
    pub session: Session,
    pub server: Rc<JoinedServer>,
}

impl PartialEq for Connection {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.server, &other.server)
    }
}

/// waits on whichever timer the platform has
pub async fn sleep(duration: Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    tokio::time::sleep(duration).await;

    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::sleep(duration).await;
}

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let mut connection = use_signal(|| None::<Connection>);
    let mut notice = use_signal(|| None::<String>);

    let view = match connection() {
        Some(current) => rsx! {
            server::ServerView {
                connection: current,
                on_disconnected: move |reason: String| {
                    connection.set(None);
                    notice.set(Some(reason));
                },
            }
        },
        None => rsx! {
            login::Login {
                notice: notice(),
                on_connected: move |signed_in: Connection| {
                    notice.set(None);
                    connection.set(Some(signed_in));
                },
            }
        },
    };

    rsx! {
        document::Title { "Accordance" }
        document::Stylesheet { href: STYLE }
        {view}
    }
}
