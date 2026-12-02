//! The Settings view (`docs/design/archsage-sapphire-voice-settings.png`): a settings
//! list beside the page it opens, in place of the main pane. The Server group holds the
//! administration pages, each shown only to members with the permission it needs.
//! Pages arrive in slices (docs/PLAN.md, "Admin screens"); Overview is the first.

use crate::{
    Connection,
    brand::{Branding, ServerEmblem},
    icons::{Icon, Svg},
};
use accordance_api::{GeneralSettings, Invite, NewInvite, types::OWNER_ROLE_ID};
use dioxus::prelude::*;
use serde_json::{Map, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsPage {
    Overview,
    Invites,
}

impl SettingsPage {
    fn label(self) -> &'static str {
        match self {
            SettingsPage::Overview => "Overview",
            SettingsPage::Invites => "Invites",
        }
    }

    fn icon(self) -> Icon {
        match self {
            SettingsPage::Overview => Icon::Overview,
            SettingsPage::Invites => Icon::Link,
        }
    }

    /// the permission the page needs
    fn permission(self) -> &'static str {
        match self {
            SettingsPage::Overview => "MANAGE_SETTINGS",
            SettingsPage::Invites => "MANAGE_INVITES",
        }
    }
}

const SERVER_PAGES: &[SettingsPage] = &[SettingsPage::Overview, SettingsPage::Invites];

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
                    SettingsPage::Invites => rsx! {
                        InvitesPage { connection: connection.clone() }
                    },
                }
            }
        }
    }
}

/// a yes/no setting on the Overview page: its server key, label and explanation
const SWITCHES: &[(&str, &str, &str)] = &[
    (
        "allowNewUsers",
        "Open sign-ups",
        "Anyone can create an account; when off, new members need an invite.",
    ),
    (
        "directMessagesEnabled",
        "Direct messages",
        "Members can message each other privately.",
    ),
    (
        "enableSearch",
        "Message search",
        "Members can search message history.",
    ),
    (
        "enableLinkPreviews",
        "Link previews",
        "Show a preview under links in messages.",
    ),
    (
        "showWelcomeDialog",
        "Welcome message",
        "Show the welcome dialog on a member's first join.",
    ),
    (
        "webRtcSimulcastEnabled",
        "Video layers",
        "Send several video qualities so each viewer gets one that fits.",
    ),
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
        async move {
            session
                .get_settings()
                .await
                .map_err(|error| error.to_string())
        }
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

/// choices for a new invite: (label, value). Uses: 0 is unlimited
const USE_CHOICES: &[(&str, i64)] = &[
    ("No limit", 0),
    ("1 use", 1),
    ("5 uses", 5),
    ("10 uses", 10),
    ("25 uses", 25),
    ("100 uses", 100),
];
/// expiry: hours from now, 0 for never
const EXPIRY_CHOICES: &[(&str, i64)] = &[
    ("Never", 0),
    ("1 hour", 1),
    ("1 day", 24),
    ("7 days", 24 * 7),
    ("30 days", 24 * 30),
];

const HOUR_MS: i64 = 3_600_000;

/// "expires in 3 days", "expired", or "never expires"
fn expiry_text(expires_at: Option<i64>, now: i64) -> String {
    let Some(at) = expires_at.filter(|at| *at != 0) else {
        return "Never expires".into();
    };
    let left = at - now;
    if left <= 0 {
        return "Expired".into();
    }
    // rounded up, so a fresh 7 day invite reads 7 days rather than 6
    let up = |unit_ms: i64| (left + unit_ms - 1) / unit_ms;
    let (amount, unit) = if left > 24 * HOUR_MS {
        (up(24 * HOUR_MS), "day")
    } else if left > HOUR_MS {
        (up(HOUR_MS), "hour")
    } else {
        (up(60_000), "minute")
    };
    let plural = if amount == 1 { "" } else { "s" };
    format!("Expires in {amount} {unit}{plural}")
}

fn uses_text(invite: &Invite) -> String {
    match invite.max_uses.filter(|max| *max > 0) {
        Some(max) => format!("{} of {max} uses", invite.uses),
        None if invite.uses == 1 => "1 use".into(),
        None => format!("{} uses", invite.uses),
    }
}

/// what the server accepts for a custom code (`INVITE_CODE_REGEX`, 4 to 64 characters)
fn valid_code(code: &str) -> bool {
    (4..=64).contains(&code.chars().count())
        && code
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

#[component]
fn InvitesPage(connection: Connection) -> Element {
    let session = connection.session.clone();
    let mut invites = use_resource(move || {
        let session = session.clone();
        async move { session.invites().await.map_err(|error| error.to_string()) }
    });
    let mut creating = use_signal(|| false);
    let mut copied = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let base = connection.session.server().as_str().to_owned();
    let now = crate::now_millis();

    let current = invites.read().clone();

    rsx! {
        header { class: "settings-header",
            div {
                h2 { "Invites" }
                p { class: "secondary", "Links that let people join, with optional limits and a role." }
            }
        }
        if let Some(link) = copied() {
            div { class: "settings-card invite-link",
                small { class: "secondary", "Invite link (copied)" }
                input { readonly: true, value: "{link}", onfocus: move |_| { document::eval("document.activeElement.select()"); } }
            }
        }
        match current {
            None => rsx! { p { class: "secondary", "Loading…" } },
            Some(Err(message)) => rsx! { p { class: "error", role: "alert", "{message}" } },
            Some(Ok(list)) if list.is_empty() => rsx! {
                p { class: "secondary", "No invites yet." }
            },
            Some(Ok(list)) => rsx! {
                ul { class: "settings-card settings-list",
                    for invite in list {
                        li { key: "{invite.id}", class: "list-row",
                            span { class: "list-icon", Svg { icon: Icon::Link } }
                            div { class: "list-main",
                                strong { class: "code", "{invite.code}" }
                                small { class: "secondary",
                                    "{uses_text(&invite)} · {expiry_text(invite.expires_at, now)} · by {invite.creator.name}"
                                }
                            }
                            if let Some(role) = &invite.role {
                                span { class: "chip", style: "--chip: {role.color}", "{role.name}" }
                            }
                            button {
                                class: "quiet",
                                title: "Copy invite link",
                                onclick: {
                                    let link = format!("{base}/?invite={}", invite.code);
                                    move |_| {
                                        let script = format!(
                                            "navigator.clipboard && navigator.clipboard.writeText({})",
                                            serde_json::to_string(&link).unwrap_or_default()
                                        );
                                        document::eval(&script);
                                        copied.set(Some(link.clone()));
                                    }
                                },
                                Svg { icon: Icon::Copy }
                                "Copy link"
                            }
                            button {
                                class: "icon-button danger",
                                aria_label: "Delete invite {invite.code}",
                                title: "Delete invite",
                                onclick: {
                                    let session = connection.session.clone();
                                    let id = invite.id;
                                    move |_| {
                                        let session = session.clone();
                                        spawn(async move {
                                            match session.delete_invite(id).await {
                                                Ok(()) => invites.restart(),
                                                Err(e) => error.set(Some(e.to_string())),
                                            }
                                        });
                                    }
                                },
                                Svg { icon: Icon::Trash }
                            }
                        }
                    }
                }
            },
        }
        if let Some(message) = error() {
            p { class: "error", role: "alert", "{message}" }
        }
        if creating() {
            NewInviteForm {
                connection: connection.clone(),
                on_cancel: move |_| creating.set(false),
                on_created: move |_| {
                    creating.set(false);
                    invites.restart();
                },
            }
        } else {
            div {
                button {
                    class: "quiet",
                    onclick: move |_| creating.set(true),
                    Svg { icon: Icon::Plus }
                    "Create invite"
                }
            }
        }
    }
}

#[component]
fn NewInviteForm(
    connection: Connection,
    on_cancel: EventHandler<()>,
    on_created: EventHandler<()>,
) -> Element {
    let mut uses = use_signal(|| 0_i64);
    let mut hours = use_signal(|| 24 * 7_i64);
    let mut role = use_signal(|| None::<i64>);
    let mut code = use_signal(String::new);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    // the default role is everyone's already; the owner role cannot be handed out
    let roles: Vec<_> = connection
        .server
        .roles
        .iter()
        .filter(|role| role.id != OWNER_ROLE_ID && !role.is_default)
        .cloned()
        .collect();
    let custom = code.read().trim().to_owned();
    let code_ok = custom.is_empty() || valid_code(&custom);

    let create = move |_| {
        let session = connection.session.clone();
        let invite = NewInvite {
            max_uses: uses(),
            expires_at: (hours() > 0).then(|| crate::now_millis() + hours() * HOUR_MS),
            role_id: role(),
            code: (!custom.is_empty()).then(|| custom.clone()),
        };
        saving.set(true);
        error.set(None);
        spawn(async move {
            let result = session.create_invite(&invite).await;
            saving.set(false);
            match result {
                Ok(()) => on_created.call(()),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        section { class: "settings-card invite-form",
            h3 { "New invite" }
            div { class: "form-grid",
                label { class: "field",
                    "Uses"
                    select {
                        onchange: move |event| uses.set(event.value().parse().unwrap_or(0)),
                        for (label, value) in USE_CHOICES.iter() {
                            option { value: "{value}", selected: uses() == *value, "{label}" }
                        }
                    }
                }
                label { class: "field",
                    "Expires after"
                    select {
                        onchange: move |event| hours.set(event.value().parse().unwrap_or(0)),
                        for (label, value) in EXPIRY_CHOICES.iter() {
                            option { value: "{value}", selected: hours() == *value, "{label}" }
                        }
                    }
                }
                if !roles.is_empty() {
                    label { class: "field",
                        "Also give role"
                        select {
                            onchange: move |event| role.set(event.value().parse().ok()),
                            option { value: "", selected: role().is_none(), "None" }
                            for item in roles {
                                option { value: "{item.id}", selected: role() == Some(item.id), "{item.name}" }
                            }
                        }
                    }
                }
                label { class: "field",
                    "Code (optional)"
                    input {
                        placeholder: "Random",
                        maxlength: "64",
                        autocapitalize: "off",
                        spellcheck: "false",
                        value: "{code}",
                        oninput: move |event| code.set(event.value()),
                    }
                }
            }
            if !code_ok {
                p { class: "error", "Use 4 to 64 letters, digits, _ or -." }
            }
            if let Some(message) = error() {
                p { class: "error", role: "alert", "{message}" }
            }
            div { class: "settings-actions",
                button { class: "quiet", onclick: move |_| on_cancel.call(()), "Cancel" }
                button {
                    class: "primary",
                    disabled: saving() || !code_ok,
                    onclick: create,
                    if saving() { "Creating…" } else { "Create invite" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_reads_rounded_up() {
        let now = 1_000_000;
        assert_eq!(expiry_text(None, now), "Never expires");
        assert_eq!(expiry_text(Some(now - 1), now), "Expired");
        assert_eq!(
            expiry_text(Some(now + 7 * 24 * HOUR_MS - 5), now),
            "Expires in 7 days"
        );
        assert_eq!(
            expiry_text(Some(now + HOUR_MS + 1), now),
            "Expires in 2 hours"
        );
        assert_eq!(expiry_text(Some(now + 90_000), now), "Expires in 2 minutes");
    }

    #[test]
    fn custom_codes() {
        assert!(valid_code("friends-2026"));
        assert!(!valid_code("abc"));
        assert!(!valid_code("has space"));
    }
}
