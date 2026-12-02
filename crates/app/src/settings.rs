//! The Settings view (`docs/design/archsage-sapphire-voice-settings.png`): a settings
//! list beside the page it opens, in place of the main pane. The Server group holds the
//! administration pages, each shown only to members with the permission it needs.
//! Pages arrive in slices (docs/PLAN.md, "Admin screens"); Overview is the first.

use crate::{
    Connection,
    brand::{Branding, ServerEmblem},
    icons::{Icon, Svg},
};
use accordance_api::GeneralSettings;
use dioxus::prelude::*;
use serde_json::{Map, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsPage {
    Overview,
}

impl SettingsPage {
    fn label(self) -> &'static str {
        match self {
            SettingsPage::Overview => "Overview",
        }
    }

    fn icon(self) -> Icon {
        match self {
            SettingsPage::Overview => Icon::Overview,
        }
    }

    /// the permission the page needs
    fn permission(self) -> &'static str {
        match self {
            SettingsPage::Overview => "MANAGE_SETTINGS",
        }
    }
}

const SERVER_PAGES: &[SettingsPage] = &[SettingsPage::Overview];

/// the server pages this member may open, in list order
pub fn available_pages(connection: &Connection) -> Vec<SettingsPage> {
    SERVER_PAGES
        .iter()
        .copied()
        .filter(|page| connection.server.can(page.permission()))
        .collect()
}

#[component]
pub fn SettingsView(
    connection: Connection,
    page: SettingsPage,
    on_page: EventHandler<SettingsPage>,
    branding: Branding,
    on_edit_branding: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    let pages = available_pages(&connection);

    rsx! {
        div { class: "settings",
            nav { class: "settings-nav", aria_label: "Settings",
                div { class: "settings-nav-header",
                    h1 { "Settings" }
                    button {
                        class: "icon-button",
                        aria_label: "Close settings",
                        title: "Close settings",
                        onclick: move |_| on_close.call(()),
                        Svg { icon: Icon::Close }
                    }
                }
                h3 { "Server" }
                for item in pages {
                    button {
                        key: "{item.label()}",
                        class: if item == page { "row selected" } else { "row" },
                        aria_current: if item == page { "page" } else { "false" },
                        onclick: move |_| on_page.call(item),
                        Svg { icon: item.icon() }
                        span { "{item.label()}" }
                    }
                }
            }
            div { class: "settings-page",
                match page {
                    SettingsPage::Overview => rsx! {
                        OverviewPage { connection: connection.clone(), branding, on_edit_branding }
                    },
                }
            }
        }
    }
}

/// a yes/no setting on the Overview page: its server key, label and explanation
const SWITCHES: &[(&str, &str, &str)] = &[
    ("allowNewUsers", "Open sign-ups", "Anyone can create an account; when off, new members need an invite."),
    ("directMessagesEnabled", "Direct messages", "Members can message each other privately."),
    ("enableSearch", "Message search", "Members can search message history."),
    ("enableLinkPreviews", "Link previews", "Show a preview under links in messages."),
    ("showWelcomeDialog", "Welcome message", "Show the welcome dialog on a member's first join."),
    ("webRtcSimulcastEnabled", "Video layers", "Send several video qualities so each viewer gets one that fits."),
];

fn switch_value(settings: &GeneralSettings, key: &str) -> bool {
    match key {
        "allowNewUsers" => settings.allow_new_users,
        "directMessagesEnabled" => settings.direct_messages_enabled,
        "enableSearch" => settings.enable_search,
        "enableLinkPreviews" => settings.enable_link_previews,
        "showWelcomeDialog" => settings.show_welcome_dialog,
        "webRtcSimulcastEnabled" => settings.web_rtc_simulcast_enabled,
        _ => false,
    }
}

/// the server's description limit (`zGeneralSettings.description`)
const DESCRIPTION_MAX: usize = 128;

#[component]
fn OverviewPage(
    connection: Connection,
    branding: Branding,
    on_edit_branding: EventHandler<()>,
) -> Element {
    let session = connection.session.clone();
    let mut loaded = use_resource(move || {
        let session = session.clone();
        async move { session.get_settings().await.map_err(|error| error.to_string()) }
    });

    let current = loaded.read().clone();
    let settings = match current {
        None => return rsx! { p { class: "secondary", "Loading…" } },
        Some(Err(message)) => return rsx! { p { class: "error", role: "alert", "{message}" } },
        Some(Ok(settings)) => settings,
    };

    rsx! {
        OverviewForm {
            key: "{settings.name}-{settings.description.clone().unwrap_or_default()}",
            connection,
            settings,
            branding,
            on_edit_branding,
            on_saved: move |_| loaded.restart(),
        }
    }
}

#[component]
fn OverviewForm(
    connection: Connection,
    settings: GeneralSettings,
    branding: Branding,
    on_edit_branding: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    let original = settings.clone();
    let mut description = use_signal(|| settings.description.clone().unwrap_or_default());
    let mut switches = use_signal(|| {
        SWITCHES
            .iter()
            .map(|(key, _, _)| (*key, switch_value(&settings, key)))
            .collect::<Vec<_>>()
    });
    let mut saving = use_signal(|| false);
    let mut status = use_signal(|| None::<Result<&'static str, String>>);

    let changes = {
        let mut values = Map::new();
        let text = description.read().clone();
        if text != original.description.clone().unwrap_or_default() {
            values.insert("description".into(), Value::from(text));
        }
        for (key, on) in switches.read().iter() {
            if *on != switch_value(&original, key) {
                values.insert((*key).into(), Value::from(*on));
            }
        }
        values
    };
    let too_long = description.read().chars().count() > DESCRIPTION_MAX;
    let can_save = !changes.is_empty() && !too_long && !saving();

    let save = {
        let changes = changes.clone();
        move |_| {
            let session = connection.session.clone();
            let changes = changes.clone();
            saving.set(true);
            status.set(None);
            spawn(async move {
                let result = session.update_settings(changes).await;
                saving.set(false);
                match result {
                    Ok(()) => {
                        status.set(Some(Ok("Saved.")));
                        on_saved.call(());
                    }
                    Err(error) => status.set(Some(Err(error.to_string()))),
                }
            });
        }
    };

    rsx! {
        header { class: "settings-header",
            div {
                h2 { "Overview" }
                p { class: "secondary", "The server's name, description and what members can do." }
            }
        }
        section { class: "settings-card branding-row",
            ServerEmblem { logo_url: branding.logo_url.clone(), size: 48 }
            div { class: "branding-row-text",
                strong { "{branding.name}" }
                small { class: "secondary", "Name and emblem" }
            }
            button {
                class: "quiet",
                onclick: move |_| on_edit_branding.call(()),
                Svg { icon: Icon::Sliders }
                "Edit"
            }
        }
        label { class: "field",
            "Description"
            textarea {
                rows: "3",
                value: "{description}",
                oninput: move |event| description.set(event.value()),
            }
        }
        if too_long {
            p { class: "error", "Use up to {DESCRIPTION_MAX} characters." }
        }
        section { class: "settings-card switch-list",
            for (index, (key, label, help)) in SWITCHES.iter().enumerate() {
                label { key: "{key}", class: "switch-row",
                    input {
                        r#type: "checkbox",
                        checked: switches.read()[index].1,
                        onchange: move |event| switches.write()[index].1 = event.checked(),
                    }
                    span { class: "switch-text",
                        strong { "{label}" }
                        small { class: "secondary", "{help}" }
                    }
                }
            }
        }
        div { class: "settings-actions",
            match status() {
                Some(Ok(message)) => rsx! { span { class: "secondary", role: "status", "{message}" } },
                Some(Err(message)) => rsx! { span { class: "error", role: "alert", "{message}" } },
                None => rsx! {},
            }
            button {
                class: "primary",
                disabled: !can_save,
                onclick: save,
                if saving() { "Saving…" } else { "Save changes" }
            }
        }
    }
}
