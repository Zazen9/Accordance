//! Saved servers (desktop): the menu under the server name at the top of the sidebar,
//! and the short list on the sign-in cards. One server is connected at a time, so leaving
//! one during a call asks first.

use crate::{
    icons::{Icon, Svg},
    saved_sign_in::{SavedServer, SavedServers},
};
use dioxus::prelude::*;

/// a browser page belongs to one server; other servers need a cross-origin policy first
pub const SUPPORTED: bool = cfg!(not(target_arch = "wasm32"));

#[derive(Clone, PartialEq)]
pub enum ServerAction {
    Open(String),
    Add,
    Remove(String),
}

/// tells apart servers with the same name
fn host(address: &str) -> &str {
    address.split_once("://").map_or(address, |(_, host)| host)
}

/// other servers to open from a sign-in or "could not connect" card
#[component]
pub fn ServerChoices(servers: Vec<SavedServer>, on_open: EventHandler<String>) -> Element {
    if !SUPPORTED || servers.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "server-choices",
            span { class: "field-label", "Saved servers" }
            for server in servers {
                button {
                    key: "{server.address}",
                    r#type: "button",
                    class: "row",
                    title: "{server.address}",
                    onclick: {
                        let address = server.address.clone();
                        move |_| on_open.call(address.clone())
                    },
                    span { class: "server-label",
                            span { "{server.name}" }
                            if server.name != server.address {
                                small { class: "secondary", {host(&server.address)} }
                            }
                        }
                }
            }
        }
    }
}

/// the open menu, below the server's name card
#[component]
pub fn ServerMenu(
    current: String,
    in_call: bool,
    on_action: EventHandler<ServerAction>,
    on_close: EventHandler<()>,
) -> Element {
    let servers = use_context::<Signal<SavedServers>>();
    let mut pending = use_signal(|| None::<ServerAction>);
    let active = current.clone();

    let choose = use_callback(move |action: ServerAction| {
        let leaves = match &action {
            ServerAction::Open(address) if *address == active => {
                on_close.call(());
                return;
            }
            ServerAction::Remove(address) => *address == active,
            _ => true,
        };
        if matches!(action, ServerAction::Remove(_)) || (in_call && leaves) {
            pending.set(Some(action));
        } else {
            on_action.call(action);
        }
    });

    if let Some(action) = pending() {
        let (question, yes) = match &action {
            ServerAction::Open(_) => ("Switching servers ends your call.".to_owned(), "Switch"),
            ServerAction::Add => ("Adding a server ends your call.".to_owned(), "Continue"),
            ServerAction::Remove(address) => {
                let name = servers
                    .read()
                    .servers
                    .iter()
                    .find(|server| server.address == *address)
                    .map_or_else(|| address.clone(), |server| server.name.clone());
                let call = if in_call && *address == current {
                    " This ends your call."
                } else {
                    ""
                };
                (
                    format!("Remove {name} and sign out of it on this computer?{call}"),
                    "Remove",
                )
            }
        };
        return rsx! {
            div { class: "server-menu", role: "alertdialog",
                p { "{question}" }
                div { class: "dialog-actions",
                    button { onclick: move |_| pending.set(None), "Cancel" }
                    button {
                        class: "primary",
                        onclick: move |_| {
                            let remove = matches!(action, ServerAction::Remove(_));
                            on_action.call(action.clone());
                            if remove {
                                pending.set(None);
                            }
                        },
                        "{yes}"
                    }
                }
            }
        };
    }

    rsx! {
        div { class: "server-menu", aria_label: "Servers",
            for server in servers.read().servers.clone() {
                div { key: "{server.address}", class: "server-menu-row",
                    button {
                        class: if server.address == current { "row selected" } else { "row" },
                        aria_current: server.address == current,
                        title: "{server.address}",
                        onclick: {
                            let address = server.address.clone();
                            move |_| choose.call(ServerAction::Open(address.clone()))
                        },
                        span { class: "server-label",
                            span { "{server.name}" }
                            if server.name != server.address {
                                small { class: "secondary", {host(&server.address)} }
                            }
                        }
                    }
                    button {
                        class: "icon-button",
                        aria_label: "Remove {server.name}",
                        title: "Remove",
                        onclick: {
                            let address = server.address.clone();
                            move |_| choose.call(ServerAction::Remove(address.clone()))
                        },
                        Svg { icon: Icon::Trash, size: 16 }
                    }
                }
            }
            button {
                class: "row",
                onclick: move |_| choose.call(ServerAction::Add),
                Svg { icon: Icon::Plus }
                "Add a server"
            }
        }
    }
}
