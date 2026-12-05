//! Server branding: each server shows its own emblem and name, which its owners set
//! (the reference backend's server name and logo, `others.updateSettings` and
//! `others.changeLogo`, MANAGE_SETTINGS). Without a logo, or when it fails to load, the
//! default Accordance emblem stands in.

use crate::{
    file_picker::{FilePicker, IMAGE, PickedFile},
    icons::{BrandMark, Icon, Svg},
    sleep,
};
use accordance_api::Session;
use dioxus::prelude::*;
use std::time::Duration;

/// the server's name and logo as shown in the workspace
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Branding {
    pub name: String,
    pub logo_url: Option<String>,
    pub attachment_limit: Option<u64>,
}

/// the server's own limits apply too (`storageMaxAvatarSize`); this only stops an
/// obviously wrong file before uploading it
const MAX_LOGO_BYTES: u64 = 5 * 1024 * 1024;
/// what the server accepts for a name (`zGeneralSettings.name`)
const NAME_LENGTH: std::ops::RangeInclusive<usize> = 2..=24;

/// the server's logo, or the default emblem; square, `size` pixels
#[component]
pub fn ServerEmblem(logo_url: Option<String>, #[props(default = 36)] size: u32) -> Element {
    let mut failed = use_signal(|| None::<String>);
    let usable = logo_url.filter(|url| failed.read().as_ref() != Some(url));

    match usable {
        Some(url) => rsx! {
            img {
                class: "server-logo",
                width: "{size}",
                height: "{size}",
                src: "{url}",
                alt: "",
                onerror: move |_| failed.set(Some(url.clone())),
            }
        },
        None => rsx! {
            BrandMark { size }
        },
    }
}

/// fetches the server's branding: the name from `joinServer` straight away, the logo from
/// `GET /info`; again whenever an owner changes the settings
pub fn use_branding(
    session: Session,
    name: String,
    attachment_limit: Option<u64>,
) -> Signal<Branding> {
    let mut branding = use_signal(|| Branding {
        name,
        attachment_limit,
        ..Branding::default()
    });

    use_future(move || {
        let session = session.clone();

        async move {
            refresh(&session, &mut branding).await;

            let Ok(mut updates) = session.on_server_settings_update() else {
                return;
            };

            while let Some(update) = updates
                .next_as::<accordance_api::types::PublicSettings>()
                .await
            {
                if let Ok(settings) = update {
                    let mut current = branding.write();
                    current.name = settings.name;
                    current.attachment_limit = settings.storage_upload_max_file_size;
                }

                // the logo is not in the public settings; a change to it publishes the
                // settings too, so read it again
                refresh(&session, &mut branding).await;
            }
        }
    });

    branding
}

async fn refresh(session: &Session, branding: &mut Signal<Branding>) {
    if let Ok(info) = session.server_info().await {
        let logo_url = info.logo.as_ref().map(|logo| session.public_file_url(logo));
        let mut current = branding.write();

        current.name = info.name;
        current.logo_url = logo_url;
    }
}

/// how often the sign in screen asks the server again, so a name or emblem changed in
/// `config.ini` or the admin panel shows without reloading
const PREVIEW_REFRESH_TICKS: u32 = 20;
/// one tick; an address change waits one tick for typing to stop
const PREVIEW_TICK: Duration = Duration::from_millis(500);

/// what `GET /info` says about the address on the sign in screen: read after typing
/// stops, then again every 10 seconds while the screen is open
pub fn use_server_preview(address: Signal<String>) -> Signal<Option<Branding>> {
    let mut preview = use_signal(|| None::<Branding>);

    use_future(move || async move {
        let mut fetched_for = None::<String>;
        let mut seen = String::new();
        let mut ticks = 0;

        loop {
            let current = address.peek().clone();
            let settled = current == seen;
            seen = current.clone();
            let due =
                fetched_for.as_deref() != Some(current.as_str()) || ticks >= PREVIEW_REFRESH_TICKS;

            if settled && due {
                ticks = 0;
                fetched_for = Some(current.clone());
                let fetched = async {
                    let server = accordance_api::ServerUrl::parse(&current).ok()?;
                    let info = accordance_api::server_info(&server).await.ok()?;
                    Some(Branding {
                        logo_url: info
                            .logo
                            .as_ref()
                            .map(|logo| accordance_api::public_file_url(&server, logo)),
                        name: info.name,
                        ..Branding::default()
                    })
                }
                .await;
                // a fetch for an address the user has since changed is dropped
                if *address.peek() == current && *preview.peek() != fetched {
                    preview.set(fetched);
                }
            }

            sleep(PREVIEW_TICK).await;
            ticks += 1;
        }
    });

    preview
}

/// the owner's branding editor: the server name and logo
#[component]
pub fn BrandingDialog(
    connection: crate::Connection,
    branding: Branding,
    on_close: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    crate::escape::use_escape(on_close);
    let original_name = branding.name.clone();
    let mut name = use_signal(|| branding.name.clone());
    let mut file = use_signal(|| None::<PickedFile>);
    let mut remove_logo = use_signal(|| false);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let trimmed = name.read().trim().to_owned();
    let name_valid = NAME_LENGTH.contains(&trimmed.chars().count());
    let changed = trimmed != original_name || file.read().is_some() || remove_logo();
    let preview = if remove_logo() {
        None
    } else {
        branding.logo_url.clone()
    };

    let save = move |_| {
        if saving() {
            return;
        }

        let session = connection.session.clone();
        let new_name = name.read().trim().to_owned();
        let rename = new_name != original_name;
        let logo = file();
        let remove = remove_logo();

        saving.set(true);
        error.set(None);

        spawn(async move {
            let result = async {
                if rename {
                    session
                        .update_server_name(&new_name)
                        .await
                        .map_err(|e| e.to_string())?;
                }

                // the picker read and size checked it when it was chosen
                if let Some(logo) = logo {
                    let id = session
                        .upload_file(&logo.name, logo.bytes)
                        .await
                        .map_err(|e| e.to_string())?;

                    session
                        .change_logo(Some(&id))
                        .await
                        .map_err(|e| e.to_string())?;
                } else if remove {
                    session.change_logo(None).await.map_err(|e| e.to_string())?;
                }

                Ok(())
            }
            .await;

            saving.set(false);

            match result {
                Ok(()) => on_saved.call(()),
                Err(message) => error.set(Some(message)),
            }
        });
    };

    rsx! {
        div {
            class: "backdrop",
            div { class: "dialog", role: "dialog", aria_modal: "true", aria_label: "Server branding",
                div { class: "dialog-header",
                    h2 { "Server branding" }
                    button {
                        class: "icon-button",
                        aria_label: "Close",
                        onclick: move |_| on_close.call(()),
                        Svg { icon: Icon::Close }
                    }
                }
                p { class: "secondary", "The name and emblem everyone sees for this server." }
                div { class: "branding-preview",
                    if file.read().is_some() {
                        span { class: "chip", "New image: {file.read().as_ref().map(|f| f.name.clone()).unwrap_or_default()}" }
                    } else {
                        ServerEmblem { logo_url: preview, size: 56 }
                    }
                    strong { "{trimmed}" }
                }
                label { class: "field",
                    "Server name"
                    input {
                        value: "{name}",
                        maxlength: "24",
                        oninput: move |event| name.set(event.value()),
                    }
                }
                if !name_valid {
                    p { class: "error", "Use 2 to 24 characters." }
                }
                div { class: "field",
                    "Emblem image"
                    FilePicker {
                        class: "quiet file-button",
                        title: "Choose an emblem image (up to 5 MiB)",
                        kind: IMAGE,
                        max_bytes: MAX_LOGO_BYTES,
                        disabled: saving(),
                        on_pick: move |picked: Result<PickedFile, String>| match picked {
                            Ok(picked) => {
                                error.set(None);
                                remove_logo.set(false);
                                file.set(Some(picked));
                            }
                            Err(message) => error.set(Some(message)),
                        },
                        Svg { icon: Icon::Paperclip }
                        "Choose image…"
                    }
                }
                if branding.logo_url.is_some() || file.read().is_some() {
                    crate::settings::Switch {
                        label: "Use the default Accordance emblem",
                        checked: remove_logo(),
                        compact: true,
                        on_change: move |on| {
                            remove_logo.set(on);
                            if on {
                                file.set(None);
                            }
                        },
                    }
                }
                if let Some(message) = error() {
                    p { class: "error", role: "alert", "{message}" }
                }
                div { class: "dialog-actions",
                    button { class: "quiet", onclick: move |_| on_close.call(()), "Cancel" }
                    button {
                        class: "primary",
                        disabled: saving() || !name_valid || !changed,
                        onclick: save,
                        if saving() { "Saving…" } else { "Save" }
                    }
                }
            }
        }
    }
}
