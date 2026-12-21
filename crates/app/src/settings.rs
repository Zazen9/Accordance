//! The Settings view (`docs/design/archsage-sapphire-voice-settings.png`): a settings
//! list beside the page it opens, in place of the main pane. The Server group holds the
//! administration pages, each shown only to members with the permission it needs.
//! Overview is the first page.

use crate::{
    Connection,
    brand::{Branding, ServerEmblem},
    file_picker::{FilePicker, FilesPicker, IMAGE, PickedFile},
    icons::{Icon, Svg},
    server::SettingPicker,
};
use accordance_api::{
    AdminMember, GeneralSettings, Invite, MemberSession, NewInvite, OverrideTarget, RoleDetails,
    RoleUpdate,
    types::{Category, Channel, ChannelType, OWNER_ROLE_ID, PublicUser},
};
use dioxus::prelude::*;
use serde_json::{Map, Value};
use std::{collections::BTreeMap, rc::Rc, time::Duration};

/// every member by id, kept live by the workspace (role changes arrive as user updates)
pub type Members = Signal<BTreeMap<i64, PublicUser>>;
/// channels and categories by id, kept live by the workspace from the server's events
pub type Channels = Signal<BTreeMap<i64, Channel>>;
pub type Categories = Signal<BTreeMap<i64, Category>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsPage {
    Profile,
    Appearance,
    Audio,
    Notifications,
    About,
    Overview,
    Channels,
    Roles,
    Invites,
    Moderation,
    Emojis,
    Soundboard,
    Storage,
}

impl SettingsPage {
    fn label(self) -> &'static str {
        match self {
            SettingsPage::Profile => "Profile",
            SettingsPage::Appearance => "Appearance",
            SettingsPage::Audio => "Audio",
            SettingsPage::Notifications => "Notifications",
            SettingsPage::About => "About",
            SettingsPage::Overview => "Overview",
            SettingsPage::Channels => "Channels",
            SettingsPage::Roles => "Roles",
            SettingsPage::Invites => "Invites",
            SettingsPage::Moderation => "Moderation",
            SettingsPage::Emojis => "Emojis",
            SettingsPage::Soundboard => "Soundboard",
            SettingsPage::Storage => "Storage",
        }
    }

    fn icon(self) -> Icon {
        match self {
            SettingsPage::Profile => Icon::Users,
            SettingsPage::Appearance => Icon::Palette,
            SettingsPage::Audio => Icon::Mic,
            SettingsPage::Notifications => Icon::Bell,
            SettingsPage::About => Icon::Overview,
            SettingsPage::Overview => Icon::Overview,
            SettingsPage::Channels => Icon::Hash,
            SettingsPage::Roles => Icon::Shield,
            SettingsPage::Invites => Icon::Link,
            SettingsPage::Moderation => Icon::Gavel,
            SettingsPage::Emojis => Icon::Smile,
            SettingsPage::Soundboard => Icon::Speaker,
            SettingsPage::Storage => Icon::Database,
        }
    }

    /// the permission the page needs
    fn permission(self) -> Option<&'static str> {
        match self {
            SettingsPage::Profile
            | SettingsPage::Appearance
            | SettingsPage::Audio
            | SettingsPage::Notifications
            | SettingsPage::About => None,
            SettingsPage::Overview => Some("MANAGE_SETTINGS"),
            SettingsPage::Channels => Some("MANAGE_CHANNELS"),
            SettingsPage::Roles => Some("MANAGE_ROLES"),
            SettingsPage::Invites => Some("MANAGE_INVITES"),
            SettingsPage::Moderation => Some("MANAGE_USERS"),
            SettingsPage::Emojis => Some("MANAGE_EMOJIS"),
            SettingsPage::Soundboard => Some("MANAGE_SOUNDBOARD"),
            SettingsPage::Storage => Some("MANAGE_STORAGE"),
        }
    }
}

const SERVER_PAGES: &[SettingsPage] = &[
    SettingsPage::Overview,
    SettingsPage::Channels,
    SettingsPage::Roles,
    SettingsPage::Invites,
    SettingsPage::Moderation,
    SettingsPage::Emojis,
    SettingsPage::Soundboard,
    SettingsPage::Storage,
];

/// the server pages this member may open, in list order
fn available_pages(connection: &Connection) -> Vec<SettingsPage> {
    SERVER_PAGES
        .iter()
        .copied()
        .filter(|page| {
            page.permission()
                .is_some_and(|permission| connection.server.can(permission))
                || (*page == SettingsPage::Channels
                    && (connection.server.can("MANAGE_CATEGORIES")
                        || connection.server.can("MANAGE_CHANNEL_PERMISSIONS")))
        })
        .collect()
}

#[component]
pub fn SettingsView(
    connection: Connection,
    members: Members,
    channels: Channels,
    categories: Categories,
    page: SettingsPage,
    voice: Signal<Option<Rc<voice_engine::Voice>>>,
    mic_clipping: bool,
    test_blocked: bool,
    /// the microphones and speakers, as the voice controls list them
    devices: Resource<voice_engine::Result<voice_engine::AudioDevices>>,
    on_page: EventHandler<SettingsPage>,
    branding: Branding,
    on_edit_branding: EventHandler<()>,
    on_edit_profile: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    crate::escape::use_escape(on_close);
    let pages = available_pages(&connection);
    // personal pages need no permission
    let page = if pages.contains(&page) || page.permission().is_none() {
        page
    } else {
        SettingsPage::Appearance
    };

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
                h3 { "Personal" }
                button {
                    class: if page == SettingsPage::Profile { "row selected" } else { "row" },
                    aria_current: if page == SettingsPage::Profile { "page" } else { "false" },
                    onclick: move |_| on_page.call(SettingsPage::Profile),
                    Svg { icon: Icon::Users }
                    span { "Profile" }
                }
                button {
                    class: if page == SettingsPage::Appearance { "row selected" } else { "row" },
                    aria_current: if page == SettingsPage::Appearance { "page" } else { "false" },
                    onclick: move |_| on_page.call(SettingsPage::Appearance),
                    Svg { icon: Icon::Palette }
                    span { "Appearance" }
                }
                button {
                    class: if page == SettingsPage::Audio { "row selected" } else { "row" },
                    aria_current: if page == SettingsPage::Audio { "page" } else { "false" },
                    onclick: move |_| on_page.call(SettingsPage::Audio),
                    Svg { icon: Icon::Mic }
                    span { "Audio" }
                }
                button {
                    class: if page == SettingsPage::Notifications { "row selected" } else { "row" },
                    aria_current: if page == SettingsPage::Notifications { "page" } else { "false" },
                    onclick: move |_| on_page.call(SettingsPage::Notifications),
                    Svg { icon: Icon::Bell }
                    span { "Notifications" }
                }
                button {
                    class: if page == SettingsPage::About { "row selected" } else { "row" },
                    aria_current: if page == SettingsPage::About { "page" } else { "false" },
                    onclick: move |_| on_page.call(SettingsPage::About),
                    Svg { icon: Icon::Overview }
                    span { "About" }
                }
                if !pages.is_empty() {
                    h3 { "Server" }
                }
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
                    SettingsPage::Profile => rsx! {
                        ProfilePage { connection: connection.clone(), members, on_edit_profile }
                    },
                    SettingsPage::Appearance => rsx! { crate::appearance::AppearancePage {} },
                    SettingsPage::Audio => rsx! { AudioPage { voice, devices, mic_clipping, test_blocked } },
                    SettingsPage::Notifications => rsx! { NotificationsPage {} },
                    SettingsPage::About => rsx! { AboutPage { connection: connection.clone(), in_call: voice.read().is_some() } },
                    SettingsPage::Overview => rsx! {
                        OverviewPage { connection: connection.clone(), branding, on_edit_branding }
                    },
                    SettingsPage::Channels => rsx! {
                        ChannelsPage { connection: connection.clone(), channels, categories, members }
                    },
                    SettingsPage::Roles => rsx! {
                        RolesPage {
                            connection: connection.clone(),
                            members,
                            on_channel_permissions: move |_| on_page.call(SettingsPage::Channels),
                        }
                    },
                    SettingsPage::Invites => rsx! {
                        InvitesPage { connection: connection.clone() }
                    },
                    SettingsPage::Moderation => rsx! {
                        ModerationPage { connection: connection.clone() }
                    },
                    SettingsPage::Soundboard => rsx! {
                        crate::soundboard_settings::SoundboardSettings { connection: connection.clone() }
                    },
                    SettingsPage::Emojis => rsx! {
                        EmojisPage { connection: connection.clone() }
                    },
                    SettingsPage::Storage => rsx! {
                        StoragePage { connection: connection.clone() }
                    },
                }
            }
        }
    }
}

#[component]
fn NotificationsPage() -> Element {
    use crate::{notifications::NotificationPreferences, prefs::Preferences};

    let mut preferences = use_context::<Signal<Preferences>>();
    let current = preferences.read().notifications.cooldown_minutes;
    let choices = NotificationPreferences::COOLDOWN_CHOICES.map(|minutes| {
        let label = if minutes == 0 {
            "Off".to_owned()
        } else {
            format!("{minutes} minutes")
        };
        (minutes.to_string(), label)
    });
    rsx! {
        header { class: "settings-header", h2 { "Notifications" } }
        section { class: "settings-card",
            if cfg!(any(target_arch = "wasm32", all(feature = "native", any(target_os = "linux", windows)))) {
                SettingPicker {
                    label: "Notification cooldown",
                    current: current.to_string(),
                    choices: choices.to_vec(),
                    on_change: move |value: String| {
                        if let Ok(minutes) = value.parse() {
                            preferences.write().notifications.cooldown_minutes = minutes;
                            preferences().save();
                        }
                    },
                }
                p { class: "secondary", "Minimum time between alerts. Unread counts still update as messages arrive." }
            }
            {
                #[cfg(target_arch = "wasm32")]
                {
                    rsx! { crate::notifications::BrowserNotificationSetting {} }
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    rsx! {}
                }
            }
            p { class: "secondary", "Use the bell in a chat header to mute or unmute that conversation." }
        }
    }
}

/// the app's and the server's versions, and on the desktop the update settings
#[component]
fn AboutPage(connection: Connection, in_call: bool) -> Element {
    use crate::version::{COMMIT, VERSION, build_description};

    let platform = if cfg!(target_arch = "wasm32") {
        "Browser".to_owned()
    } else {
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
    };
    let server = connection.session.server().as_str().to_owned();

    rsx! {
        section { class: "appearance-settings", aria_label: "About",
            h2 { "About" }
            div { class: "settings-card",
                ul { class: "settings-list",
                    li { class: "list-row",
                        span { class: "list-main", "Accordance" }
                        strong { "{VERSION}" }
                    }
                    li { class: "list-row",
                        span { class: "list-main", "Build" }
                        span { class: "secondary",
                            "{build_description()}"
                            if !COMMIT.is_empty() { " ({COMMIT})" }
                        }
                    }
                    li { class: "list-row",
                        span { class: "list-main", "Platform" }
                        span { class: "secondary", "{platform}" }
                    }
                    li { class: "list-row",
                        span { class: "list-main", "Server" }
                        span { class: "secondary", "{server}, version {connection.server_version}" }
                    }
                }
            }
            {
                #[cfg(any(target_os = "linux", windows))]
                {
                    rsx! { StartupSettings {} }
                }
                #[cfg(not(any(target_os = "linux", windows)))]
                {
                    rsx! {}
                }
            }
            if !cfg!(target_arch = "wasm32") {
                UpdateSettings { in_call }
            }
            if cfg!(windows) {
                p { class: "secondary",
                    "Screen sharing uses FFmpeg (LGPL 2.1 or later), whose licence is in the app's folder."
                }
            }
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
#[component]
fn StartupSettings() -> Element {
    use crate::autostart;

    let Some(executable) = autostart::executable() else {
        return rsx! {};
    };
    let mut preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let initial = use_hook(|| autostart::is_registered().map_err(|error| error.to_string()));
    let mut enabled = use_signal(|| initial.as_ref().copied().unwrap_or(false));
    let mut error = use_signal(|| initial.err());

    rsx! {
        div { class: "settings-card switch-list",
            Switch {
                label: "Launch at sign-in",
                help: "Open Accordance when you sign in to this computer.",
                checked: enabled(),
                supported: true,
                on_change: move |checked: bool| {
                    match autostart::set_registered(checked.then(|| executable.clone())) {
                        Ok(()) => {
                            enabled.set(checked);
                            error.set(None);
                            let mut current = preferences.write();
                            current.startup_initialized = true;
                            current.save();
                        }
                        Err(failure) => error.set(Some(failure.to_string())),
                    }
                },
            }
            if let Some(message) = error() {
                p { class: "card-body error", role: "alert", "Could not configure sign-in startup. {message}" }
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[component]
fn UpdateSettings(in_call: bool) -> Element {
    let _ = in_call;
    rsx! {}
}

/// checking for updates, installing one, and the two update settings
#[cfg(not(target_arch = "wasm32"))]
#[component]
fn UpdateSettings(in_call: bool) -> Element {
    use crate::update::{
        Install, InstallButton, Status, Updates, check_now, install_kind, open_page,
    };
    use crate::version::{RELEASE, RELEASES_URL};

    let mut preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let Updates(status) = use_context::<Updates>();
    let settings = preferences.read().updates.clone();
    let include_prereleases = settings.include_prereleases;
    let busy = matches!(
        status(),
        Status::Checking | Status::Downloading { .. } | Status::Installing(_)
    );
    let how = match install_kind() {
        Install::WindowsInstaller => "Updates install here and restart Accordance.",
        Install::AppImage(_) => "Updates replace this AppImage and restart it.",
        Install::Manual => {
            "This copy was not installed by an installer or AppImage: download updates yourself."
        }
    };
    let message = match status() {
        Status::Idle => String::new(),
        Status::Checking => "Checking…".into(),
        Status::UpToDate => "Accordance is up to date.".into(),
        Status::Available(release) if release.awaiting_files() => format!(
            "Accordance {} is out, but its files for this computer are still uploading: check again in a few minutes.",
            release.version
        ),
        Status::Available(release) => format!("Accordance {} is available.", release.version),
        Status::Downloading {
            release,
            done,
            total,
        } => format!(
            "Downloading Accordance {}: {}%",
            release.version,
            done * 100 / total.max(1)
        ),
        Status::Installing(release) => format!("Starting Accordance {}…", release.version),
        Status::CheckFailed(error) => format!("Could not check for updates: {error}"),
        Status::InstallFailed(release, error) => {
            format!("Could not install Accordance {}: {error}", release.version)
        }
    };
    let available = match status() {
        Status::Available(release) | Status::InstallFailed(release, _) => Some(release),
        _ => None,
    };

    rsx! {
        div { class: "settings-card",
            h3 { class: "card-title", "Updates" }
            p { class: "secondary card-body",
                "{how}"
                if !RELEASE { " Development builds only check when you ask." }
            }
            if !message.is_empty() {
                p { class: "card-body", role: "status", aria_live: "polite", "{message}" }
            }
            div { class: "card-body settings-actions",
                button {
                    disabled: busy,
                    onclick: move |_| {
                        spawn(check_now(status, include_prereleases));
                    },
                    "Check for updates"
                }
                if let Some(release) = available {
                    if release.installable() {
                        InstallButton { key: "{release.version}", release: release.clone(), in_call, label: "Update now" }
                    }
                    button {
                        onclick: {
                            let page = release.page.clone();
                            move |_| open_page(&page)
                        },
                        "Release notes"
                    }
                } else {
                    button {
                        onclick: move |_| open_page(RELEASES_URL),
                        "All releases"
                    }
                }
            }
            div { class: "switch-list",
                Switch {
                    label: "Check automatically",
                    help: "Asks GitHub for new releases when Accordance starts and every six hours.",
                    checked: settings.check_automatically,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.updates.check_automatically = checked;
                        current.save();
                    },
                }
                Switch {
                    label: "Include pre-releases",
                    help: "Offers test versions before they are marked stable.",
                    checked: include_prereleases,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.updates.include_prereleases = checked;
                        current.save();
                    },
                }
            }
        }
    }
}

#[component]
fn AudioPage(
    voice: Signal<Option<Rc<voice_engine::Voice>>>,
    mic_clipping: bool,
    test_blocked: bool,
    devices: Resource<voice_engine::Result<voice_engine::AudioDevices>>,
) -> Element {
    let mut preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let found = devices
        .read()
        .as_ref()
        .and_then(|found| found.as_ref().ok())
        .cloned();
    let joined = voice.read().is_some();
    let microphone = preferences.read().microphone;
    let supported = voice_engine::microphone_controls();
    let isolation_help = if cfg!(target_arch = "wasm32") {
        "Uses RNNoise to reduce background noise. If RNNoise is unavailable, browser noise suppression applies on the next join."
    } else {
        "Removes background noise such as keyboards, fans and traffic. Voices near your microphone still come through."
    };

    rsx! {
        section { class: "appearance-settings", aria_label: "Audio",
            h2 { "Audio" }
            if cfg!(target_arch = "wasm32") {
                p { class: "secondary", "Saved in this browser. Automatic gain, speech-aware gating, and microphone dynamics apply the next time you join voice." }
            } else {
                p { class: "secondary", "Saved on this device. Automatic gain, speech-aware gating, and microphone dynamics apply the next time you join voice." }
            }
            div { class: "settings-card",
                h3 { class: "card-title", "Devices" }
                p { class: "secondary card-body",
                    if joined { "Changes apply the next time you join voice." } else { "Used when you join a voice channel." }
                }
                div { class: "card-body",
                    crate::server::DevicePicker {
                        label: "Microphone",
                        devices: found.as_ref().map(|found| found.inputs.clone()),
                        selected: preferences.read().input_device.clone(),
                        disabled: false,
                        on_change: move |id| {
                            let mut current = preferences.write();
                            current.input_device = id;
                            current.save();
                        },
                    }
                    crate::server::DevicePicker {
                        label: "Speakers",
                        devices: found.as_ref().map(|found| found.outputs.clone()),
                        selected: preferences.read().output_device.clone(),
                        disabled: false,
                        on_change: move |id| {
                            let mut current = preferences.write();
                            current.output_device = id;
                            current.save();
                        },
                    }
                }
                div { class: "card-body settings-actions",
                    button { class: "quiet", onclick: move |_| devices.restart(), "Refresh devices" }
                }
            }
            div { class: "settings-card",
                h3 { class: "card-title", "Private microphone test" }
                if test_blocked || voice.read().as_ref().is_some_and(|v| !v.microphone_muted()) {
                    p { class: "secondary card-body", "Mute your call microphone and stop sharing before testing." }
                } else {
                    MicPreview {}
                }
            }
            div { class: "settings-card switch-list",
                {
                    #[cfg(target_arch = "wasm32")]
                    {
                        let notice = voice.read().as_ref().and_then(|voice| voice.microphone_processing_notice());
                        rsx! {
                            if let Some(notice) = notice {
                                p { class: "card-body secondary", "{notice}" }
                            }
                        }
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    { rsx! {} }
                }
                Switch {
                    label: "Noise gate",
                    help: "Silences the microphone below the threshold. With the speech-aware gate on, both must open, which keeps out quieter voices such as a TV or someone across the room.",
                    checked: microphone.noise_gate,
                    supported: supported.noise_gate,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.microphone.noise_gate = checked;
                        current.save();
                        let settings = current.microphone;
                        drop(current);
                        if let Some(voice) = voice.peek().as_ref() {
                            voice.set_microphone_gate(settings);
                        }
                    },
                }
                if supported.noise_gate {
                    NoiseGateThreshold { voice, mic_clipping }
                } else if mic_clipping {
                    div { class: "card-body", MicClipWarning {} }
                }
                Switch {
                    label: "Speech-aware gate",
                    help: "Sends your microphone only while RNNoise hears speech, holding through brief pauses, so keyboards, clicks and other sounds between sentences stay out. Applies on the next join.",
                    checked: microphone.speech_gate,
                    supported: supported.speech_gate,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.microphone.speech_gate = checked;
                        current.save();
                    },
                }
                Switch {
                    label: "Acoustic echo cancellation",
                    help: "Reduces sound from your speakers that feeds back into your microphone. Applies on the next join.",
                    checked: microphone.echo_cancellation,
                    supported: supported.echo_cancellation,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.microphone.echo_cancellation = checked;
                        current.save();
                    },
                }
                Switch {
                    label: "Automatic mic gain",
                    help: "Adjusts microphone gain as you speak. Turn it off to use the input level set on your device. Applies on the next join.",
                    checked: microphone.automatic_gain,
                    supported: supported.automatic_gain,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.microphone.automatic_gain = checked;
                        current.save();
                    },
                }
                Switch {
                    label: "Noise cancellation",
                    help: isolation_help,
                    checked: microphone.voice_isolation,
                    supported: supported.voice_isolation,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.microphone.voice_isolation = checked;
                        current.save();
                        let settings = current.microphone;
                        drop(current);
                        // RNNoise switches live. The browser fallback applies on join.
                        if let Some(voice) = voice.peek().as_ref() {
                            voice.set_microphone_gate(settings);
                        }
                    },
                }
                if supported.enhanced_isolation {
                    Switch {
                        label: "Enhanced voice isolation",
                        help: "Noise cancellation uses a larger speech model, which keeps your voice clearer in noise. It uses more CPU and adds 10 ms of delay. Off uses RNNoise. Switches immediately, so you can compare them in a call.",
                        checked: microphone.enhanced_isolation,
                        supported: microphone.voice_isolation,
                        on_change: move |checked| {
                            let mut current = preferences.write();
                            current.microphone.enhanced_isolation = checked;
                            current.save();
                            let settings = current.microphone;
                            drop(current);
                            if let Some(voice) = voice.peek().as_ref() {
                                voice.set_microphone_gate(settings);
                            }
                        },
                    }
                }
            }
            div { class: "settings-card switch-list",
                h3 { class: "card-title", "Microphone dynamics" }
                Switch {
                    label: "Compressor",
                    help: "Tames loud peaks in the microphone audio you send.",
                    checked: preferences.read().microphone_dynamics.compressor,
                    supported: !cfg!(target_arch = "wasm32") || supported.noise_gate,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.microphone_dynamics.compressor = checked;
                        current.save();
                    },
                }
                Switch {
                    label: "Expander",
                    help: "Turns down quiet background sound in the microphone audio you send.",
                    checked: preferences.read().microphone_dynamics.expander,
                    supported: !cfg!(target_arch = "wasm32") || supported.noise_gate,
                    on_change: move |checked| {
                        let mut current = preferences.write();
                        current.microphone_dynamics.expander = checked;
                        current.save();
                    },
                }
            }

        }
    }
}

#[component]
fn NoiseGateThreshold(
    voice: Signal<Option<Rc<voice_engine::Voice>>>,
    mic_clipping: bool,
) -> Element {
    use dioxus::html::input_data::MouseButton;
    use voice_engine::{MAX_GATE_DBFS, MIN_GATE_DBFS};

    const STEP: i32 = 3;
    let mut preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let threshold = preferences
        .read()
        .microphone
        .gate_threshold_dbfs
        .clamp(MIN_GATE_DBFS, MAX_GATE_DBFS);
    let joined = voice.read().is_some();
    let mut input = use_signal(|| MIN_GATE_DBFS);
    use_future(move || async move {
        loop {
            let level = voice
                .peek()
                .as_ref()
                .map_or(0.0, |voice| voice.microphone_input_level());
            let dbfs = (20.0 * level.log10()).round() as i32;
            let dbfs = dbfs.clamp(MIN_GATE_DBFS, MAX_GATE_DBFS);
            if dbfs != *input.peek() {
                input.set(dbfs);
            }
            crate::sleep(Duration::from_millis(100)).await;
        }
    });

    let mut set_threshold = move |dbfs: i32| {
        let dbfs = dbfs.clamp(MIN_GATE_DBFS, MAX_GATE_DBFS);
        if preferences.peek().microphone.gate_threshold_dbfs == dbfs {
            return;
        }
        let mut current = preferences.write();
        current.microphone.gate_threshold_dbfs = dbfs;
        current.save();
        let settings = current.microphone;
        drop(current);
        if let Some(voice) = voice.peek().as_ref() {
            voice.set_microphone_gate(settings);
        }
    };
    let selected = ((threshold - MIN_GATE_DBFS + STEP / 2) / STEP) * STEP + MIN_GATE_DBFS;
    let input = input();
    rsx! {
        div { class: "gate-threshold",
            div { class: "gate-labels",
                strong { "Gate threshold" }
                span { "{threshold} dBFS" }
            }
            div {
                class: "gate-slider",
                role: "slider",
                tabindex: "0",
                aria_label: "Noise gate threshold",
                aria_valuemin: "{MIN_GATE_DBFS}",
                aria_valuemax: "{MAX_GATE_DBFS}",
                aria_valuenow: "{threshold}",
                aria_valuetext: "{threshold} dBFS",
                onkeydown: move |event| {
                    let value = match event.key() {
                        Key::ArrowLeft | Key::ArrowDown => threshold - STEP,
                        Key::ArrowRight | Key::ArrowUp => threshold + STEP,
                        Key::Home => MIN_GATE_DBFS,
                        Key::End => MAX_GATE_DBFS,
                        _ => return,
                    };
                    event.prevent_default();
                    set_threshold(value);
                },
                for dbfs in (MIN_GATE_DBFS..=MAX_GATE_DBFS).step_by(STEP as usize) {
                    span {
                        key: "{dbfs}",
                        class: if dbfs == selected { "gate-step selected" } else { "gate-step" },
                        "data-level": joined && input > MIN_GATE_DBFS && dbfs <= input,
                        onclick: move |_| set_threshold(dbfs),
                        onmousemove: move |event| {
                            if event.held_buttons().contains(MouseButton::Primary) {
                                set_threshold(dbfs);
                            }
                        },
                    }
                }
            }
            div { class: "gate-labels secondary",
                span { "{MIN_GATE_DBFS}" }
                if joined && input > MIN_GATE_DBFS {
                    span { "Input {input} dBFS" }
                } else if joined {
                    span { "Input ≤ {MIN_GATE_DBFS} dBFS" }
                } else {
                    span { "Join voice to see input" }
                }
                span { "{MAX_GATE_DBFS}" }
            }
            if mic_clipping {
                MicClipWarning {}
            }
        }
    }
}

#[component]
pub(crate) fn MicClipWarning() -> Element {
    rsx! {
        span { class: "mic-clip-warning", role: "status", "Mic clipping. Lower input gain." }
    }
}

/// A yes/no choice as a button: checkboxes do not respond in the desktop renderer.
#[component]
pub(crate) fn Switch(
    #[props(into)] label: String,
    #[props(into, default)] help: String,
    checked: bool,
    #[props(default = true)] supported: bool,
    /// without the padding of a row in a settings card
    #[props(default)]
    compact: bool,
    on_change: EventHandler<bool>,
) -> Element {
    rsx! {
        button {
            class: if compact { "switch-row switch compact" } else { "switch-row switch" },
            r#type: "button",
            role: "switch",
            aria_label: "{label}",
            aria_checked: checked,
            disabled: !supported,
            onclick: move |_| {
                if supported {
                    on_change.call(!checked);
                }
            },
            span { class: "switch-state", aria_hidden: "true",
                if checked { "On" } else { "Off" }
            }
            span { class: "switch-text",
                if compact { span { "{label}" } } else { strong { "{label}" } }
                if !help.is_empty() {
                    small { class: "secondary", "{help}" }
                }
                if !supported && cfg!(target_arch = "wasm32") {
                    small { class: "secondary", "Unavailable in this browser" }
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
                Switch {
                    key: "{key}",
                    label: *label,
                    help: *help,
                    checked: switches.read()[index].1,
                    on_change: move |on| switches.write()[index].1 = on,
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

/// (value, label) pairs for a `SettingPicker`
fn number_choices(choices: &[(&str, i64)]) -> Vec<(String, String)> {
    choices
        .iter()
        .map(|(label, value)| (value.to_string(), (*label).to_owned()))
        .collect()
}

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
                SettingPicker {
                    label: "Uses",
                    choices: number_choices(USE_CHOICES),
                    current: uses().to_string(),
                    on_change: move |value: String| uses.set(value.parse().unwrap_or(0)),
                }
                SettingPicker {
                    label: "Expires after",
                    choices: number_choices(EXPIRY_CHOICES),
                    current: hours().to_string(),
                    on_change: move |value: String| hours.set(value.parse().unwrap_or(0)),
                }
                if !roles.is_empty() {
                    SettingPicker {
                        label: "Also give role",
                        choices: std::iter::once((String::new(), "None".to_owned()))
                            .chain(roles.iter().map(|item| (item.id.to_string(), item.name.clone())))
                            .collect::<Vec<_>>(),
                        current: role().map(|id| id.to_string()).unwrap_or_default(),
                        on_change: move |value: String| role.set(value.parse().ok()),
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

/// a permission as the role editor offers it: (name, label, explanation)
type PermissionChoice = (&'static str, &'static str, &'static str);

const MEMBER_PERMISSIONS: &[PermissionChoice] = &[
    ("SEND_MESSAGES", "Send messages", "Write in text channels."),
    (
        "REACT_TO_MESSAGES",
        "React to messages",
        "Add emoji reactions.",
    ),
    ("PIN_MESSAGES", "Pin messages", "Pin and unpin messages."),
    ("UPLOAD_FILES", "Upload files", "Attach files to messages."),
    (
        "SET_PROFILE_IMAGE",
        "Change profile image",
        "Set an avatar and banner.",
    ),
    (
        "JOIN_VOICE_CHANNELS",
        "Join voice channels",
        "Talk in voice channels.",
    ),
    ("SHARE_SCREEN", "Share screen", "Share a screen in calls."),
    (
        "ENABLE_WEBCAM",
        "Enable webcam",
        "Turn on a camera in calls.",
    ),
    (
        "SEND_VOICE_REACTION",
        "React in voice",
        "Send emoji reactions in calls.",
    ),
];
const ADMIN_PERMISSIONS: &[PermissionChoice] = &[
    (
        "MANAGE_CHANNELS",
        "Manage channels",
        "Create, rename and delete channels.",
    ),
    (
        "MANAGE_CHANNEL_PERMISSIONS",
        "Manage channel permissions",
        "Set channel access for roles and members.",
    ),
    (
        "MANAGE_CATEGORIES",
        "Manage categories",
        "Create, rename and delete categories.",
    ),
    (
        "MANAGE_ROLES",
        "Manage roles",
        "Create, edit and delete roles, and assign them.",
    ),
    (
        "MANAGE_SOUNDBOARD",
        "Manage soundboard",
        "Add, replace and remove server soundboard clips.",
    ),
    (
        "MANAGE_EMOJIS",
        "Manage emojis",
        "Add, rename and delete server emojis.",
    ),
    (
        "MANAGE_SETTINGS",
        "Manage server settings",
        "Change the name, emblem and server options.",
    ),
    (
        "MANAGE_USERS",
        "Manage members",
        "Kick, ban and remove members, and see their sessions.",
    ),
    (
        "MOVE_MEMBERS",
        "Move members",
        "Move members between voice channels.",
    ),
    (
        "SET_COMMANDER",
        "Pick the Commander",
        "Choose who others in a call quiet down for.",
    ),
    (
        "MANAGE_MESSAGES",
        "Manage messages",
        "Edit or delete anyone's messages.",
    ),
    (
        "MANAGE_STORAGE",
        "Manage storage",
        "Change upload limits and quotas.",
    ),
    (
        "MANAGE_INVITES",
        "Manage invites",
        "Create and delete invites.",
    ),
    (
        "VIEW_USER_SENSITIVE_DATA",
        "See sensitive member data",
        "See members' sign-in names and addresses.",
    ),
];

/// role colours to pick from; any `#rrggbb` can be typed too
const ROLE_COLORS: &[&str] = &[
    "#ffffff", "#a5bbff", "#7ec8e3", "#a9c5ae", "#e3b75f", "#f0a070", "#ffc0bc", "#c9a5ff",
];

/// the server's per-member quota limit (`STORAGE_MAX_QUOTA_PER_USER`, 100 GiB)
const MAX_QUOTA_GIB: f64 = 100.0;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

fn valid_color(color: &str) -> bool {
    let hex = color.strip_prefix('#').unwrap_or("");
    matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

fn member_count(members: &BTreeMap<i64, PublicUser>, role_id: i64) -> usize {
    members
        .values()
        .filter(|member| member.role_ids.contains(&role_id))
        .count()
}

fn role_icon(role: &RoleDetails) -> Icon {
    if role.id == OWNER_ROLE_ID {
        Icon::Crown
    } else if role.is_default {
        Icon::Users
    } else {
        Icon::Shield
    }
}

#[component]
fn RolesPage(
    connection: Connection,
    members: Members,
    on_channel_permissions: EventHandler<()>,
) -> Element {
    let session = connection.session.clone();
    let mut roles = use_resource(move || {
        let session = session.clone();
        async move { session.roles().await.map_err(|error| error.to_string()) }
    });
    let mut editing = use_signal(|| None::<i64>);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let current = roles.read().clone();
    let list = match current {
        None => return rsx! { p { class: "secondary", "Loading…" } },
        Some(Err(message)) => return rsx! { p { class: "error", role: "alert", "{message}" } },
        Some(Ok(list)) => list,
    };

    if let Some(role) = editing().and_then(|id| list.iter().find(|role| role.id == id).cloned()) {
        return rsx! {
            RoleEditor {
                key: "{role.id}",
                connection,
                members,
                role,
                on_back: move |_| editing.set(None),
                on_changed: move |_| roles.restart(),
                on_deleted: move |_| {
                    editing.set(None);
                    roles.restart();
                },
            }
        };
    }

    let create = move |_| {
        let session = connection.session.clone();
        busy.set(true);
        error.set(None);
        spawn(async move {
            match session.create_role().await {
                Ok(id) => {
                    roles.restart();
                    editing.set(Some(id));
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            busy.set(false);
        });
    };

    rsx! {
        header { class: "settings-header",
            div {
                h2 { "Roles" }
                p { class: "secondary", "Manage server roles and their permissions." }
            }
            if connection.server.can("MANAGE_CHANNEL_PERMISSIONS") {
                button {
                    class: "quiet",
                    title: "Per-channel access for roles and members, on the Channels page",
                    onclick: move |_| on_channel_permissions.call(()),
                    Svg { icon: Icon::Sliders }
                    "Channel permissions"
                }
            }
        }
        ul { class: "settings-card settings-list",
            for role in list {
                li { key: "{role.id}",
                    button {
                        class: "list-row list-button",
                        onclick: move |_| editing.set(Some(role.id)),
                        span { class: "list-icon", style: "--chip: {role.color}", Svg { icon: role_icon(&role) } }
                        span { class: "list-main",
                            strong { "{role.name}" }
                            if role.is_default {
                                small { class: "secondary", "Default role for new members" }
                            }
                        }
                        span { class: "secondary list-count",
                            {
                                let count = member_count(&members.read(), role.id);
                                if count == 1 { "1 member".to_string() } else { format!("{count} members") }
                            }
                        }
                        Svg { icon: Icon::ChevronRight }
                    }
                }
            }
        }
        if let Some(message) = error() {
            p { class: "error", role: "alert", "{message}" }
        }
        div {
            button {
                class: "quiet",
                disabled: busy(),
                onclick: create,
                Svg { icon: Icon::Plus }
                "Create role"
            }
        }
    }
}

/// a role change's outcome in the editor's status line; a success reloads the roles
fn report(
    mut status: Signal<Option<Result<&'static str, String>>>,
    on_changed: EventHandler<()>,
    result: Result<(), accordance_api::Error>,
    done: &'static str,
) {
    match result {
        Ok(()) => {
            status.set(Some(Ok(done)));
            on_changed.call(());
        }
        Err(error) => status.set(Some(Err(error.to_string()))),
    }
}

#[component]
fn RoleEditor(
    connection: Connection,
    members: Members,
    role: RoleDetails,
    on_back: EventHandler<()>,
    on_changed: EventHandler<()>,
    on_deleted: EventHandler<()>,
) -> Element {
    let is_owner = role.id == OWNER_ROLE_ID;
    let mut name = use_signal(|| role.name.clone());
    let mut color = use_signal(|| role.color.clone());
    let mut granted = use_signal(|| role.permissions.clone());
    let mut quota_on = use_signal(|| role.storage_quota_override_enabled);
    let mut quota_gib = use_signal(|| format!("{}", role.storage_space_quota as f64 / GIB));
    let mut saving = use_signal(|| false);
    let mut confirm_delete = use_signal(|| false);
    let mut status = use_signal(|| None::<Result<&'static str, String>>);
    let mut adding = use_signal(|| None::<i64>);

    let trimmed = name.read().trim().to_owned();
    let name_ok = (1..=26).contains(&trimmed.chars().count());
    let color_ok = valid_color(&color.read());
    let quota: Option<f64> = quota_gib
        .read()
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|gib| (0.0..=MAX_QUOTA_GIB).contains(gib));
    let quota_ok = !quota_on() || quota.is_some();
    let can_save = name_ok && color_ok && quota_ok && !saving();

    let role_members: Vec<PublicUser> = members
        .read()
        .values()
        .filter(|member| member.role_ids.contains(&role.id))
        .cloned()
        .collect();
    let others: Vec<PublicUser> = members
        .read()
        .values()
        .filter(|member| !member.role_ids.contains(&role.id))
        .cloned()
        .collect();

    let save = {
        let session = connection.session.clone();
        let role = role.clone();
        move |_| {
            let session = session.clone();
            let update = RoleUpdate {
                role_id: role.id,
                name: name.read().trim().to_owned(),
                color: color.read().clone(),
                permissions: granted.read().clone(),
                storage_quota_override_enabled: quota_on(),
                storage_space_quota: (quota.unwrap_or(0.0) * GIB).round() as i64,
            };
            saving.set(true);
            status.set(None);
            spawn(async move {
                let result = session.update_role(&update).await;
                saving.set(false);
                report(status, on_changed, result, "Saved.");
            });
        }
    };

    let set_member = {
        let session = connection.session.clone();
        let role_id = role.id;
        move |user_id: i64, give: bool| {
            let session = session.clone();
            status.set(None);
            spawn(async move {
                let result = session.set_member_role(user_id, role_id, give).await;
                let done = if give { "Role given." } else { "Role removed." };
                report(status, on_changed, result, done);
            });
        }
    };

    let make_default = {
        let session = connection.session.clone();
        let role_id = role.id;
        move |_| {
            let session = session.clone();
            spawn(async move {
                let result = session.set_default_role(role_id).await;
                report(status, on_changed, result, "Now the default role.");
            });
        }
    };

    let delete = {
        let session = connection.session.clone();
        let role_id = role.id;
        move |_| {
            if !confirm_delete() {
                confirm_delete.set(true);
                return;
            }
            let session = session.clone();
            spawn(async move {
                match session.delete_role(role_id).await {
                    Ok(()) => on_deleted.call(()),
                    Err(e) => status.set(Some(Err(e.to_string()))),
                }
            });
        }
    };

    let groups: [(&str, &[PermissionChoice]); 2] = [
        ("Members", MEMBER_PERMISSIONS),
        ("Administration", ADMIN_PERMISSIONS),
    ];

    rsx! {
        header { class: "settings-header",
            div {
                button {
                    class: "link-back",
                    onclick: move |_| on_back.call(()),
                    Svg { icon: Icon::ChevronLeft, size: 16 }
                    "Roles"
                }
                h2 { style: "color: {color}", "{trimmed}" }
            }
        }
        div { class: "form-grid",
            label { class: "field",
                "Name"
                input { maxlength: "26", value: "{name}", oninput: move |event| name.set(event.value()) }
            }
            div { class: "field",
                "Colour"
                div { class: "color-row",
                    for preset in ROLE_COLORS.iter() {
                        button {
                            key: "{preset}",
                            class: if *color.read() == *preset { "swatch selected" } else { "swatch" },
                            style: "background: {preset}",
                            aria_label: "Colour {preset}",
                            onclick: move |_| color.set(preset.to_string()),
                        }
                    }
                    input {
                        class: "color-input",
                        maxlength: "7",
                        value: "{color}",
                        aria_label: "Colour code",
                        oninput: move |event| color.set(event.value()),
                    }
                }
            }
        }
        if !name_ok {
            p { class: "error", "Use 1 to 26 characters." }
        }
        if !color_ok {
            p { class: "error", "Use a colour code such as #a5bbff." }
        }
        if is_owner {
            p { class: "secondary", "The owner role always has every permission." }
        } else {
            for (title, list) in groups {
                section { key: "{title}", class: "settings-card switch-list",
                    h3 { class: "card-title", "{title}" }
                    for (permission, label, help) in list.iter() {
                        Switch {
                            key: "{permission}",
                            label: *label,
                            help: *help,
                            checked: granted.read().iter().any(|held| held == permission),
                            on_change: move |on| {
                                let mut list = granted.write();
                                list.retain(|held| held != permission);
                                if on {
                                    list.push(permission.to_string());
                                }
                            },
                        }
                    }
                }
            }
        }
        section { class: "settings-card switch-list",
            Switch {
                label: "Own storage quota",
                help: "Give members of this role a different upload space than the server's.",
                checked: quota_on(),
                on_change: move |on| quota_on.set(on),
            }
            if quota_on() {
                label { class: "field quota-field",
                    "Space per member (GiB, up to 100)"
                    input {
                        inputmode: "decimal",
                        value: "{quota_gib}",
                        oninput: move |event| quota_gib.set(event.value()),
                    }
                }
                if !quota_ok {
                    p { class: "error quota-field", "Use a number from 0 to 100." }
                }
            }
        }
        div { class: "settings-actions",
            match status() {
                Some(Ok(message)) => rsx! { span { class: "secondary", role: "status", "{message}" } },
                Some(Err(message)) => rsx! { span { class: "error", role: "alert", "{message}" } },
                None => rsx! {},
            }
            button { class: "primary", disabled: !can_save, onclick: save,
                if saving() { "Saving…" } else { "Save role" }
            }
        }
        section { class: "settings-card",
            h3 { class: "card-title", "Members with this role" }
            if role_members.is_empty() {
                p { class: "secondary card-body", "Nobody yet." }
            }
            ul { class: "settings-list",
                for member in role_members {
                    li { key: "{member.id}", class: "list-row",
                        span { class: "list-main", "{member.name}" }
                        button {
                            class: "icon-button danger",
                            aria_label: "Remove {member.name} from this role",
                            title: "Remove from role",
                            onclick: {
                                let mut set_member = set_member.clone();
                                move |_| set_member(member.id, false)
                            },
                            Svg { icon: Icon::Close }
                        }
                    }
                }
            }
            if !others.is_empty() {
                div { class: "add-member card-body",
                    SettingPicker {
                        label: "Member to add",
                        choices: std::iter::once((String::new(), "Add a member…".to_owned()))
                            .chain(others.iter().map(|member| (member.id.to_string(), member.name.clone())))
                            .collect::<Vec<_>>(),
                        current: adding().map(|id| id.to_string()).unwrap_or_default(),
                        on_change: move |value: String| adding.set(value.parse().ok()),
                    }
                    button {
                        class: "quiet",
                        disabled: adding().is_none(),
                        onclick: {
                            let mut set_member = set_member.clone();
                            move |_| {
                                if let Some(user_id) = adding() {
                                    adding.set(None);
                                    set_member(user_id, true);
                                }
                            }
                        },
                        Svg { icon: Icon::Plus }
                        "Add"
                    }
                }
            }
        }
        if !is_owner {
            div { class: "settings-actions role-danger",
                if !role.is_default {
                    button { class: "quiet", onclick: make_default, "Make default role" }
                }
                if !role.is_default && !role.is_persistent {
                    button {
                        class: if confirm_delete() { "danger-button" } else { "quiet" },
                        onclick: delete,
                        Svg { icon: Icon::Trash }
                        if confirm_delete() { "Confirm delete" } else { "Delete role" }
                    }
                }
            }
        }
    }
}

/// "just now", "5 minutes ago", "3 hours ago", "2 days ago"
fn time_ago(at: i64, now: i64) -> String {
    let seconds = (now - at).max(0) / 1000;
    let (amount, unit) = match seconds {
        0..=59 => return "just now".into(),
        60..=3599 => (seconds / 60, "minute"),
        3600..=86_399 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    let plural = if amount == 1 { "" } else { "s" };
    format!("{amount} {unit}{plural} ago")
}

#[component]
fn ModerationPage(connection: Connection) -> Element {
    let session = connection.session.clone();
    let mut members = use_resource(move || {
        let session = session.clone();
        async move {
            session
                .admin_members()
                .await
                .map_err(|error| error.to_string())
        }
    });
    let mut open = use_signal(|| None::<i64>);

    let current = members.read().clone();
    let mut list = match current {
        None => return rsx! { p { class: "secondary", "Loading…" } },
        Some(Err(message)) => return rsx! { p { class: "error", role: "alert", "{message}" } },
        Some(Ok(list)) => list,
    };
    list.retain(|member| member.name != accordance_api::types::DELETED_USER_NAME);
    list.sort_by_key(|member| member.name.to_lowercase());
    let role_names: BTreeMap<i64, (String, String)> = connection
        .server
        .roles
        .iter()
        .map(|role| (role.id, (role.name.clone(), role.color.clone())))
        .collect();

    if let Some(member) = open().and_then(|id| list.iter().find(|member| member.id == id).cloned())
    {
        return rsx! {
            MemberDetail {
                key: "{member.id}",
                is_owner: list.iter().any(|user| {
                    user.id == connection.server.own_user_id && user.role_ids.contains(&OWNER_ROLE_ID)
                }),
                connection,
                member,
                on_back: move |_| open.set(None),
                on_changed: move |_| members.restart(),
                on_deleted: move |_| {
                    open.set(None);
                    members.restart();
                },
            }
        };
    }

    rsx! {
        header { class: "settings-header",
            div {
                h2 { "Moderation" }
                p { class: "secondary", "Members, their sessions, and kicks, bans and removals." }
            }
        }
        ul { class: "settings-card settings-list",
            for member in list {
                li { key: "{member.id}",
                    button {
                        class: "list-row list-button",
                        onclick: move |_| open.set(Some(member.id)),
                        span {
                            class: "avatar tiny",
                            style: "--hue: {crate::voice::hue(member.id)}",
                            aria_hidden: "true",
                            "{crate::voice::initials(&member.name)}"
                        }
                        span { class: "list-main",
                            strong { "{member.name}" }
                            span { class: "chip-row",
                                for role_id in member.role_ids.iter() {
                                    if let Some((name, color)) = role_names.get(role_id) {
                                        span { key: "{role_id}", class: "chip", style: "--chip: {color}", "{name}" }
                                    }
                                }
                            }
                        }
                        span { class: "secondary list-count",
                            if member.banned {
                                span { class: "error", "Banned" }
                            } else if member.session_count > 0 {
                                "Online"
                            } else {
                                "Offline"
                            }
                        }
                        Svg { icon: Icon::ChevronRight }
                    }
                }
            }
        }
    }
}

#[component]
fn MemberDetail(
    connection: Connection,
    member: AdminMember,
    is_owner: bool,
    on_back: EventHandler<()>,
    on_changed: EventHandler<()>,
    on_deleted: EventHandler<()>,
) -> Element {
    let user_id = member.id;
    let session = connection.session.clone();
    let mut sessions = use_resource(move || {
        let session = session.clone();
        async move {
            session
                .member_sessions(user_id)
                .await
                .map_err(|error| error.to_string())
        }
    });
    let mut reason = use_signal(String::new);
    let mut confirm_transfer = use_signal(|| false);
    let mut transfer_name = use_signal(String::new);
    let mut confirm_delete = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut status = use_signal(|| None::<Result<&'static str, String>>);
    let now = crate::now_millis();
    let online = member.session_count > 0;
    let is_self = user_id == connection.server.own_user_id;
    let member_is_owner = member.role_ids.contains(&OWNER_ROLE_ID);

    // runs one moderation call; a success reloads the member list and the sessions
    let act = {
        let session = connection.session.clone();
        move |action: &'static str| {
            let session = session.clone();
            let text = reason.read().trim().to_owned();
            busy.set(true);
            status.set(None);
            spawn(async move {
                let reason = Some(text.as_str());
                let (result, done) = match action {
                    "kick" => (
                        session.remove_member(user_id, false, reason).await,
                        "Kicked.",
                    ),
                    "ban" => (
                        session.remove_member(user_id, true, reason).await,
                        "Banned.",
                    ),
                    "unban" => (session.unban_member(user_id).await, "Unbanned."),
                    "transfer" => (
                        session.transfer_ownership(user_id).await,
                        "Server ownership updated.",
                    ),
                    _ => (session.delete_member(user_id).await, "Removed."),
                };
                busy.set(false);
                match result {
                    Ok(()) if action == "delete" => on_deleted.call(()),
                    Ok(()) => {
                        status.set(Some(Ok(done)));
                        sessions.restart();
                        on_changed.call(());
                    }
                    Err(error) => status.set(Some(Err(error.to_string()))),
                }
            });
        }
    };

    let current_sessions = sessions.read().clone();

    rsx! {
        header { class: "settings-header",
            div {
                button {
                    class: "link-back",
                    onclick: move |_| on_back.call(()),
                    Svg { icon: Icon::ChevronLeft, size: 16 }
                    "Moderation"
                }
                h2 { "{member.name}" }
                p { class: "secondary",
                    "Joined {time_ago(member.created_at, now)}"
                    if let Some(at) = member.last_login_at {
                        " · last signed in {time_ago(at, now)}"
                    }
                }
            }
        }
        if member.banned {
            section { class: "settings-card card-body",
                strong { class: "error", "Banned" }
                if let Some(text) = member.ban_reason.clone().filter(|text| !text.is_empty()) {
                    p { class: "secondary", "Reason: {text}" }
                }
            }
        }
        section { class: "settings-card",
            h3 { class: "card-title", "Sessions" }
            match current_sessions {
                None => rsx! { p { class: "secondary card-body", "Loading…" } },
                Some(Err(message)) => rsx! { p { class: "error card-body", "{message}" } },
                Some(Ok(list)) if list.is_empty() => rsx! { p { class: "secondary card-body", "Not connected." } },
                Some(Ok(list)) => rsx! {
                    ul { class: "settings-list",
                        for open_session in list {
                            SessionRow {
                                key: "{open_session.id}",
                                connection: connection.clone(),
                                user_id,
                                open_session,
                                now,
                                on_closed: move |_| {
                                    sessions.restart();
                                    on_changed.call(());
                                },
                            }
                        }
                    }
                },
            }
        }
        if is_owner && !member.banned {
            section { class: "settings-card invite-form",
                h3 { "Server ownership" }
                p { class: "secondary", "This account will become the only server owner. All other accounts will lose owner privileges." }
                button {
                    class: "quiet",
                    disabled: busy(),
                    onclick: move |_| {
                        transfer_name.set(String::new());
                        confirm_transfer.set(true);
                    },
                    "Make sole owner"
                }
            }
            if confirm_transfer() {
                crate::server::Modal {
                    title: "Verify ownership transfer",
                    on_close: move |_| confirm_transfer.set(false),
                    p { "Transfer sole ownership to {member.name}? Every other owner will lose ownership." }
                    label { class: "field",
                        "Type {member.name} to verify"
                        input {
                            value: "{transfer_name()}",
                            oninput: move |event| transfer_name.set(event.value()),
                        }
                    }
                    div { class: "dialog-actions",
                        button {
                            onclick: move |_| confirm_transfer.set(false),
                            "Cancel"
                        }
                        button {
                            class: "danger-button",
                            disabled: busy() || transfer_name() != member.name,
                            onclick: {
                                let mut act = act.clone();
                                let member_name = member.name.clone();
                                move |_| {
                                    if !*busy.peek() && *transfer_name.peek() == member_name {
                                        confirm_transfer.set(false);
                                        act("transfer");
                                    }
                                }
                            },
                            "Transfer ownership"
                        }
                    }
                }
            }
        }
        if !is_self && !member_is_owner {
            section { class: "settings-card invite-form",
                h3 { "Actions" }
                label { class: "field",
                    "Reason (optional, shown to them)"
                    input {
                        maxlength: "256",
                        value: "{reason}",
                        oninput: move |event| reason.set(event.value()),
                    }
                }
                div { class: "settings-actions role-danger",
                    if online && !member.banned {
                        button {
                            class: "quiet",
                            disabled: busy(),
                            onclick: {
                                let mut act = act.clone();
                                move |_| act("kick")
                            },
                            "Kick"
                        }
                    }
                    if member.banned {
                        button {
                            class: "quiet",
                            disabled: busy(),
                            onclick: {
                                let mut act = act.clone();
                                move |_| act("unban")
                            },
                            "Unban"
                        }
                    } else {
                        button {
                            class: "danger-button",
                            disabled: busy(),
                            onclick: {
                                let mut act = act.clone();
                                move |_| act("ban")
                            },
                            Svg { icon: Icon::Gavel }
                            "Ban"
                        }
                    }
                }
            }
            section { class: "settings-card invite-form",
                h3 { "Remove account" }
                p { class: "secondary", "Permanently deletes this account, its messages, files, reactions and direct conversations." }
                div { class: "settings-actions role-danger",
                    button {
                        class: if confirm_delete() { "danger-button" } else { "quiet" },
                        disabled: busy(),
                        onclick: {
                            let mut act = act.clone();
                            move |_| {
                                if confirm_delete() {
                                    act("delete");
                                } else {
                                    confirm_delete.set(true);
                                }
                            }
                        },
                        Svg { icon: Icon::Trash }
                        if confirm_delete() { "Confirm removal" } else { "Remove account" }
                    }
                }
            }
        }
        match status() {
            Some(Ok(message)) => rsx! { p { class: "secondary", role: "status", "{message}" } },
            Some(Err(message)) => rsx! { p { class: "error", role: "alert", "{message}" } },
            None => rsx! {},
        }
    }
}

#[component]
fn SessionRow(
    connection: Connection,
    user_id: i64,
    open_session: MemberSession,
    now: i64,
    on_closed: EventHandler<()>,
) -> Element {
    let mut error = use_signal(|| None::<String>);
    let device = [
        open_session.device.clone(),
        open_session.os.clone(),
        open_session
            .desktop_version
            .clone()
            .map(|version| format!("desktop app {version}"))
            .or_else(|| open_session.browser.clone()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let device = if device.is_empty() {
        "Unknown device".to_string()
    } else {
        device
    };

    rsx! {
        li { class: "list-row",
            span { class: "list-main",
                strong { "{device}" }
                small { class: "secondary",
                    "Active {time_ago(open_session.last_active_at, now)}"
                    if let Some(ip) = &open_session.ip {
                        " · {ip}"
                    }
                    if open_session.voice_channel_id.is_some() {
                        " · in a call"
                    }
                }
                if let Some(message) = error() {
                    small { class: "error", "{message}" }
                }
            }
            button {
                class: "quiet",
                title: "Disconnect this session",
                onclick: {
                    let session = connection.session.clone();
                    let id = open_session.id.clone();
                    move |_| {
                        let session = session.clone();
                        let id = id.clone();
                        spawn(async move {
                            match session.disconnect_member_session(user_id, &id, None).await {
                                Ok(()) => on_closed.call(()),
                                Err(e) => error.set(Some(e.to_string())),
                            }
                        });
                    }
                },
                "Disconnect"
            }
        }
    }
}

/// the server's own size limit applies too; this stops an obviously wrong file first
const MAX_EMOJI_BYTES: u64 = 5 * 1024 * 1024;
/// what `emojis.update` accepts (`emojis.add` trims longer names to 24)
const EMOJI_NAME_MAX: usize = 32;

/// an emoji name as members type it in `:name:`: lowercase letters, digits and `_`,
/// from a file name or what was typed
fn emoji_name(raw: &str) -> String {
    let stem = raw.rsplit_once('.').map_or(raw, |(stem, _)| stem);
    let mut name = String::new();
    for c in stem.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c);
        } else if !name.ends_with('_') {
            name.push('_');
        }
    }
    name.trim_matches('_').chars().take(24).collect()
}

// OpenMoji 16.0.0 color PNGs, CC BY-SA 4.0. See assets/openmoji/README.md.
const OPENMOJI_STARTER: &[(&str, &[u8])] = &[
    (
        "openmoji_thumbs_up",
        include_bytes!("../assets/openmoji/1F44D.png"),
    ),
    (
        "openmoji_heart",
        include_bytes!("../assets/openmoji/2764.png"),
    ),
    (
        "openmoji_laugh",
        include_bytes!("../assets/openmoji/1F602.png"),
    ),
    (
        "openmoji_party",
        include_bytes!("../assets/openmoji/1F389.png"),
    ),
    (
        "openmoji_eyes",
        include_bytes!("../assets/openmoji/1F440.png"),
    ),
    (
        "openmoji_fire",
        include_bytes!("../assets/openmoji/1F525.png"),
    ),
    (
        "openmoji_hooray",
        include_bytes!("../assets/openmoji/1F64C.png"),
    ),
    (
        "openmoji_think",
        include_bytes!("../assets/openmoji/1F914.png"),
    ),
];

async fn upload_emojis(
    session: &accordance_api::Session,
    files: Vec<(PickedFile, String)>,
) -> Result<usize, String> {
    let count = files.len();
    for (added, (file, name)) in files.into_iter().enumerate() {
        // Commit each upload before its temporary file can expire while other images upload.
        let result = async {
            let id = session
                .upload_file(&file.name, file.bytes)
                .await
                .map_err(|error| error.to_string())?;
            session
                .add_emoji(&id, &name)
                .await
                .map_err(|error| error.to_string())
        }
        .await;
        if let Err(error) = result {
            return Err(format!(
                "Added {added} of {count} emojis. Could not add {} ({error}).",
                file.name
            ));
        }
    }
    Ok(count)
}

/// an emoji as the page shows it: id, name, image link, who added it
#[derive(Clone, PartialEq)]
struct EmojiRow {
    id: i64,
    name: String,
    url: String,
    added_by: String,
}

#[component]
fn EmojisPage(connection: Connection) -> Element {
    let session = connection.session.clone();
    let mut emojis = use_resource(move || {
        let session = session.clone();
        async move {
            let list = session.emojis().await.map_err(|error| error.to_string())?;
            let mut rows: Vec<EmojiRow> = list
                .iter()
                .map(|emoji| EmojiRow {
                    id: emoji.id,
                    name: emoji.name.clone(),
                    url: session.message_file_url(&emoji.file),
                    added_by: emoji.user.name.clone(),
                })
                .collect();
            rows.sort_by(|a, b| a.name.cmp(&b.name));
            Ok::<_, String>(rows)
        }
    });
    let mut picked = use_signal(|| None::<PickedFile>);
    let mut name = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let new_name = emoji_name(&name.read());
    let can_add = picked.read().is_some() && !new_name.is_empty() && !busy();

    let add = {
        let session = connection.session.clone();
        move |_| {
            let Some(file) = picked() else { return };
            let session = session.clone();
            let name = emoji_name(&name.read());
            busy.set(true);
            error.set(None);
            spawn(async move {
                let result = async {
                    let id = session
                        .upload_file(&file.name, file.bytes)
                        .await
                        .map_err(|e| e.to_string())?;
                    session
                        .add_emoji(&id, &name)
                        .await
                        .map_err(|e| e.to_string())
                }
                .await;
                busy.set(false);
                match result {
                    Ok(()) => {
                        picked.set(None);
                        emojis.restart();
                    }
                    Err(message) => error.set(Some(message)),
                }
            });
        }
    };

    let mut bulk_status = use_signal(|| None::<String>);
    let bulk_upload = {
        let session = connection.session.clone();
        move |selection: Result<Vec<PickedFile>, String>| {
            if *busy.peek() {
                return;
            }
            bulk_status.set(None);
            error.set(None);
            let files = selection.and_then(|files| {
                files
                    .into_iter()
                    .map(|file| {
                        let name = emoji_name(&file.name);
                        if name.is_empty() {
                            Err(format!(
                                "Rename {} to include letters or digits.",
                                file.name
                            ))
                        } else {
                            Ok((file, name))
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()
            });
            let files = match files {
                Ok(files) => files,
                Err(message) => {
                    error.set(Some(message));
                    return;
                }
            };
            busy.set(true);
            let session = session.clone();
            spawn(async move {
                match upload_emojis(&session, files).await {
                    Ok(count) => bulk_status.set(Some(format!("Added {count} emojis."))),
                    Err(message) => error.set(Some(message)),
                }
                emojis.restart();
                busy.set(false);
            });
        }
    };
    let import_openmoji = {
        let session = connection.session.clone();
        move |_| {
            if *busy.peek() {
                return;
            }
            busy.set(true);
            error.set(None);
            bulk_status.set(None);
            let session = session.clone();
            spawn(async move {
                let result = async {
                    let existing = session.emojis().await.map_err(|error| error.to_string())?;
                    let files = OPENMOJI_STARTER
                        .iter()
                        .filter(|(name, _)| !existing.iter().any(|emoji| emoji.name == *name))
                        .map(|(name, bytes)| {
                            (
                                PickedFile {
                                    name: format!("{name}.png"),
                                    bytes: bytes.to_vec(),
                                },
                                (*name).to_owned(),
                            )
                        })
                        .collect();
                    upload_emojis(&session, files).await
                }
                .await;
                match result {
                    Ok(0) => bulk_status.set(Some(
                        "The OpenMoji starter pack is already installed.".into(),
                    )),
                    Ok(count) => bulk_status.set(Some(format!("Added {count} OpenMoji emojis."))),
                    Err(message) => error.set(Some(message)),
                }
                emojis.restart();
                busy.set(false);
            });
        }
    };

    let current = emojis.read().clone();

    rsx! {
        header { class: "settings-header",
            div {
                h2 { "Emojis" }
                p { class: "secondary", "Server emojis members can use as :name: and in reactions." }
            }
        }
        section { class: "settings-card invite-form",
            h3 { "Add an emoji" }
            div { class: "emoji-add",
                FilePicker {
                    class: "quiet file-button",
                    title: "Choose an image (PNG, JPEG, WebP, GIF or SVG)",
                    kind: IMAGE,
                    max_bytes: MAX_EMOJI_BYTES,
                    disabled: busy(),
                    on_pick: move |result: Result<PickedFile, String>| match result {
                        Ok(file) => {
                            error.set(None);
                            name.set(emoji_name(&file.name));
                            picked.set(Some(file));
                        }
                        Err(message) => error.set(Some(message)),
                    },
                    Svg { icon: Icon::Plus }
                    "Choose image…"
                }
                if let Some(file) = picked.read().as_ref() {
                    span { class: "chip", "{file.name}" }
                }
                label { class: "field emoji-name",
                    "Name"
                    input {
                        maxlength: "32",
                        placeholder: "party_parrot",
                        value: "{name}",
                        oninput: move |event| name.set(event.value()),
                    }
                }
                button { class: "primary", disabled: !can_add, onclick: add,
                    if busy() { "Adding…" } else { "Add emoji" }
                }
            }
            if !new_name.is_empty() {
                small { class: "secondary", "Members will type :{new_name}:" }
            }
        }
        section { class: "settings-card invite-form",
            h3 { "Bulk upload" }
            div { class: "emoji-add",
                FilesPicker {
                    class: "quiet file-button",
                    title: "Upload up to 20 images",
                    kind: IMAGE,
                    max_bytes: MAX_EMOJI_BYTES,
                    max_files: 20,
                    disabled: busy(),
                    on_pick: bulk_upload,
                    Svg { icon: Icon::Plus }
                    "Upload images…"
                }
                button { class: "quiet", r#type: "button", disabled: busy(), onclick: import_openmoji,
                    "Add OpenMoji starter pack"
                }
            }
            small { class: "secondary", "Bulk uploads use filenames for emoji names. Up to 5 MiB per image and 20 MiB per selection." }
            small { class: "secondary",
                "Eight starter emojis designed by "
                a { href: "https://openmoji.org/", target: "_blank", rel: "noopener noreferrer", "OpenMoji" }
                " under "
                a { href: "https://creativecommons.org/licenses/by-sa/4.0/", target: "_blank", rel: "noopener noreferrer", "CC BY-SA 4.0" }
                "."
            }
            if busy() {
                p { role: "status", "Adding emojis…" }
            } else if let Some(message) = bulk_status() {
                p { role: "status", "{message}" }
            }
        }
        if let Some(message) = error() {
            p { class: "error", role: "alert", "{message}" }
        }
        match current {
            None => rsx! { p { class: "secondary", "Loading…" } },
            Some(Err(message)) => rsx! { p { class: "error", role: "alert", "{message}" } },
            Some(Ok(rows)) if rows.is_empty() => rsx! { p { class: "secondary", "No emojis yet." } },
            Some(Ok(rows)) => rsx! {
                ul { class: "settings-card settings-list",
                    for emoji in rows {
                        EmojiItem {
                            key: "{emoji.id}",
                            connection: connection.clone(),
                            emoji,
                            on_changed: move |_| emojis.restart(),
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn EmojiItem(connection: Connection, emoji: EmojiRow, on_changed: EventHandler<()>) -> Element {
    let mut editing = use_signal(|| false);
    let mut name = use_signal(|| emoji.name.clone());
    let mut error = use_signal(|| None::<String>);
    let renamed = emoji_name(&name.read());
    let can_rename =
        !renamed.is_empty() && renamed.chars().count() <= EMOJI_NAME_MAX && renamed != emoji.name;

    let rename = {
        let session = connection.session.clone();
        let id = emoji.id;
        move |_| {
            let session = session.clone();
            let new_name = emoji_name(&name.read());
            spawn(async move {
                match session.rename_emoji(id, &new_name).await {
                    Ok(()) => {
                        editing.set(false);
                        on_changed.call(());
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };
    let delete = {
        let session = connection.session.clone();
        let id = emoji.id;
        move |_| {
            let session = session.clone();
            spawn(async move {
                match session.delete_emoji(id).await {
                    Ok(()) => on_changed.call(()),
                    Err(e) => error.set(Some(e.to_string())),
                }
            });
        }
    };

    rsx! {
        li { class: "list-row",
            img { class: "emoji-image", src: "{emoji.url}", alt: ":{emoji.name}:" }
            span { class: "list-main",
                if editing() {
                    input {
                        aria_label: "New name for :{emoji.name}:",
                        maxlength: "32",
                        value: "{name}",
                        oninput: move |event| name.set(event.value()),
                    }
                } else {
                    strong { class: "code", ":{emoji.name}:" }
                }
                small { class: "secondary", "Added by {emoji.added_by}" }
                if let Some(message) = error() {
                    small { class: "error", "{message}" }
                }
            }
            if editing() {
                button { class: "quiet", onclick: move |_| editing.set(false), "Cancel" }
                button { class: "primary", disabled: !can_rename, onclick: rename, "Save" }
            } else {
                button { class: "quiet", onclick: move |_| editing.set(true), "Rename" }
                button {
                    class: "icon-button danger",
                    aria_label: "Delete :{emoji.name}:",
                    title: "Delete emoji",
                    onclick: delete,
                    Svg { icon: Icon::Trash }
                }
            }
        }
    }
}

/// how a storage setting is shown and entered
#[derive(Clone, Copy, PartialEq)]
enum StorageKind {
    Toggle,
    /// shown in `unit` (bytes per unit, its name), stored in bytes; `0` reads "no limit"
    /// when `zero_is_unlimited`
    Size {
        unit: f64,
        name: &'static str,
        max: Option<f64>,
        min: f64,
        zero_is_unlimited: bool,
    },
    /// a whole number shown in display units, stored times `scale`
    Whole {
        scale: i64,
        min: i64,
        max: i64,
        suffix: &'static str,
    },
    Choice(&'static [(&'static str, &'static str)]),
}

const MIB: f64 = 1024.0 * 1024.0;

/// (group, server key, label, explanation, kind), in page order
const STORAGE_FIELDS: &[(&str, &str, &str, &str, StorageKind)] = &[
    (
        "Uploads",
        "storageUploadEnabled",
        "Allow uploads",
        "Members can attach files to messages.",
        StorageKind::Toggle,
    ),
    (
        "Uploads",
        "storageFileSharingInDirectMessages",
        "Files in direct messages",
        "Allow attachments in private conversations too.",
        StorageKind::Toggle,
    ),
    (
        "Uploads",
        "storageUploadMaxFileSize",
        "Largest upload",
        "One file, in MiB.",
        StorageKind::Size {
            unit: MIB,
            name: "MiB",
            max: None,
            min: 0.0,
            zero_is_unlimited: false,
        },
    ),
    (
        "Uploads",
        "storageMaxFilesPerMessage",
        "Files per message",
        "0 to 20.",
        StorageKind::Whole {
            scale: 1,
            min: 0,
            max: 20,
            suffix: "",
        },
    ),
    (
        "Uploads",
        "storageMaxAvatarSize",
        "Largest avatar",
        "In MiB.",
        StorageKind::Size {
            unit: MIB,
            name: "MiB",
            max: None,
            min: 0.0,
            zero_is_unlimited: false,
        },
    ),
    (
        "Uploads",
        "storageMaxBannerSize",
        "Largest profile banner",
        "In MiB.",
        StorageKind::Size {
            unit: MIB,
            name: "MiB",
            max: None,
            min: 0.0,
            zero_is_unlimited: false,
        },
    ),
    (
        "Space",
        "storageQuota",
        "Server quota",
        "All uploads together, in GiB; 0 for no limit.",
        StorageKind::Size {
            unit: GIB,
            name: "GiB",
            max: None,
            min: 0.0,
            zero_is_unlimited: true,
        },
    ),
    (
        "Space",
        "storageSpaceQuotaByUser",
        "Quota per member",
        "In GiB; 0 for no limit. Roles can override it.",
        StorageKind::Size {
            unit: GIB,
            name: "GiB",
            max: None,
            min: 0.0,
            zero_is_unlimited: true,
        },
    ),
    (
        "Space",
        "storageOverflowAction",
        "When the server quota is full",
        "",
        StorageKind::Choice(&[
            ("prevent", "Refuse new uploads"),
            ("delete", "Delete oldest attachments after 60 days"),
        ]),
    ),
    (
        "File links",
        "storageSignedUrlsTtlSeconds",
        "Link lifetime",
        "Sets how long a generated link works. It does not change file retention.",
        StorageKind::Whole {
            scale: 60,
            min: 1,
            max: 1440,
            suffix: "min",
        },
    ),
    (
        "File links",
        "storageSignedUrlsIncludeAssets",
        "Expire avatars and emojis too",
        "Also sign avatars, banners and emojis.",
        StorageKind::Toggle,
    ),
    (
        "Images",
        "storageImageOptimizationEnabled",
        "Recompress images",
        "Shrink uploaded images to save space.",
        StorageKind::Toggle,
    ),
    (
        "Images",
        "storageImageOptimizationQuality",
        "Quality",
        "1 to 100.",
        StorageKind::Whole {
            scale: 1,
            min: 1,
            max: 100,
            suffix: "",
        },
    ),
    (
        "Media proxy",
        "storageMediaProxyEnabled",
        "Fetch linked media through the server",
        "Members' apps load linked images and video from this server instead of the linked site.",
        StorageKind::Toggle,
    ),
    (
        "Media proxy",
        "storageMediaProxyMaxSize",
        "Largest proxied file",
        "1 to 2048 MiB.",
        StorageKind::Size {
            unit: MIB,
            name: "MiB",
            max: Some(2048.0),
            min: 1.0,
            zero_is_unlimited: false,
        },
    ),
    (
        "Media proxy",
        "storageMediaProxyTimeoutSeconds",
        "Fetch timeout",
        "1 to 60 seconds.",
        StorageKind::Whole {
            scale: 1,
            min: 1,
            max: 60,
            suffix: "s",
        },
    ),
    (
        "Media proxy",
        "storageMediaProxyCacheSeconds",
        "Cache time",
        "How long apps keep proxied media, 0 to 168 hours.",
        StorageKind::Whole {
            scale: 3600,
            min: 0,
            max: 168,
            suffix: "h",
        },
    ),
    (
        "Media proxy",
        "storageMediaProxyMaxRedirects",
        "Redirects followed",
        "0 to 10.",
        StorageKind::Whole {
            scale: 1,
            min: 0,
            max: 10,
            suffix: "",
        },
    ),
];

/// a stored value as the field shows it
fn storage_display(kind: StorageKind, value: &Value) -> String {
    match kind {
        StorageKind::Toggle => (value.as_bool() == Some(true)).to_string(),
        StorageKind::Size { unit, .. } => {
            let shown = value.as_f64().unwrap_or(0.0) / unit;
            let rounded = (shown * 100.0).round() / 100.0;
            format!("{rounded}")
        }
        StorageKind::Whole { scale, .. } => (value.as_i64().unwrap_or(0) / scale).to_string(),
        StorageKind::Choice(_) => value.as_str().unwrap_or_default().to_owned(),
    }
}

/// what the field holds, as the server stores it, or why it cannot be saved
fn storage_value(kind: StorageKind, text: &str) -> Result<Value, String> {
    match kind {
        StorageKind::Toggle => Ok(Value::from(text == "true")),
        StorageKind::Size {
            unit,
            name,
            max,
            min,
            ..
        } => {
            let number: f64 = text
                .trim()
                .parse()
                .map_err(|_| format!("Enter a number of {name}."))?;
            if number < min || max.is_some_and(|max| number > max) {
                return Err(match max {
                    Some(max) => format!("Use {min} to {max} {name}."),
                    None => format!("Use {min} {name} or more."),
                });
            }
            Ok(Value::from((number * unit).round() as i64))
        }
        StorageKind::Whole {
            scale, min, max, ..
        } => {
            let number: i64 = text
                .trim()
                .parse()
                .map_err(|_| "Enter a whole number.".to_string())?;
            if !(min..=max).contains(&number) {
                return Err(format!("Use {min} to {max}."));
            }
            Ok(Value::from(number * scale))
        }
        StorageKind::Choice(_) => Ok(Value::from(text)),
    }
}

/// bytes as "12.3 GiB", "512 MiB" or "900 KiB"
fn human_size(bytes: i64) -> String {
    let bytes = bytes as f64;
    if bytes >= GIB {
        format!("{:.1} GiB", bytes / GIB)
    } else if bytes >= MIB {
        format!("{:.0} MiB", bytes / MIB)
    } else {
        format!("{:.0} KiB", bytes / 1024.0)
    }
}

#[component]
fn StoragePage(connection: Connection) -> Element {
    let session = connection.session.clone();
    let mut loaded = use_resource(move || {
        let session = session.clone();
        async move {
            session
                .storage_overview()
                .await
                .map_err(|error| error.to_string())
        }
    });

    // kept here: the form starts again from the stored values after a save
    let status = use_signal(|| None::<Result<&'static str, String>>);

    let current = loaded.read().clone();
    let overview = match current {
        None => return rsx! { p { class: "secondary", "Loading…" } },
        Some(Err(message)) => return rsx! { p { class: "error", role: "alert", "{message}" } },
        Some(Ok(overview)) => overview,
    };
    let disk = overview.disk_metrics;
    let used_percent = if disk.total_space > 0 {
        (disk.used_space as f64 / disk.total_space as f64 * 100.0).round() as i64
    } else {
        0
    };

    rsx! {
        header { class: "settings-header",
            div {
                h2 { "Storage" }
                p { class: "secondary", "Uploads, space limits, file links and the media proxy." }
            }
        }
        section { class: "settings-card card-body disk-usage",
            div { class: "disk-line",
                strong { "{human_size(disk.used_space)} of {human_size(disk.total_space)} used" }
                span { class: "secondary", "{human_size(disk.free_space)} free" }
            }
            div { class: "meter", role: "meter", aria_valuenow: "{used_percent}", aria_valuemin: "0", aria_valuemax: "100",
                div { class: "meter-fill", style: "width: {used_percent}%" }
            }
            small { class: "secondary", "Accordance's files: {human_size(disk.accordance_used_space)}" }
        }
        // keyed by the stored values, so a save starts the form again from them
        {
            let key = serde_json::to_string(&overview.storage_settings).unwrap_or_default();
            rsx! {
                StorageForm {
                    key: "{key}",
                    connection,
                    stored: overview.storage_settings,
                    status,
                    on_saved: move |_| loaded.restart(),
                }
            }
        }
    }
}

#[component]
fn StorageForm(
    connection: Connection,
    stored: Map<String, Value>,
    status: Signal<Option<Result<&'static str, String>>>,
    on_saved: EventHandler<()>,
) -> Element {
    let original: BTreeMap<&'static str, String> = STORAGE_FIELDS
        .iter()
        .map(|(_, key, _, _, kind)| {
            (
                *key,
                storage_display(*kind, stored.get(*key).unwrap_or(&Value::Null)),
            )
        })
        .collect();
    let mut values = use_signal(|| original.clone());
    let mut saving = use_signal(|| false);
    let mut status = status;

    let mut changes = Map::new();
    let mut problems: BTreeMap<&'static str, String> = BTreeMap::new();
    for (_, key, _, _, kind) in STORAGE_FIELDS {
        let text = values.read().get(key).cloned().unwrap_or_default();
        if original.get(key) == Some(&text) {
            continue;
        }
        match storage_value(*kind, &text) {
            Ok(value) => {
                changes.insert((*key).into(), value);
            }
            Err(message) => {
                problems.insert(key, message);
            }
        }
    }
    let can_save = !changes.is_empty() && problems.is_empty() && !saving();

    let save = {
        let session = connection.session.clone();
        let changes = changes.clone();
        move |_| {
            let session = session.clone();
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

    let mut groups: Vec<&str> = Vec::new();
    for (group, ..) in STORAGE_FIELDS {
        if !groups.contains(group) {
            groups.push(group);
        }
    }

    rsx! {
        for group in groups {
            section { key: "{group}", class: "settings-card switch-list",
                h3 { class: "card-title", "{group}" }
                for (_, key, label, help, kind) in STORAGE_FIELDS.iter().filter(|field| field.0 == group) {
                    match *kind {
                        StorageKind::Toggle => rsx! {
                            Switch {
                                key: "{key}",
                                label: *label,
                                help: *help,
                                checked: values.read().get(key).map(String::as_str) == Some("true"),
                                on_change: move |on: bool| {
                                    values.write().insert(key, on.to_string());
                                },
                            }
                        },
                        StorageKind::Choice(options) => rsx! {
                            div { key: "{key}", class: "storage-field",
                                SettingPicker {
                                    label: *label,
                                    choices: options
                                        .iter()
                                        .map(|(value, text)| (value.to_string(), text.to_string()))
                                        .collect::<Vec<_>>(),
                                    current: values.read().get(key).cloned().unwrap_or_default(),
                                    on_change: move |value: String| {
                                        values.write().insert(key, value);
                                    },
                                }
                            }
                        },
                        _ => rsx! {
                            label { key: "{key}", class: "field storage-field",
                                span { "{label} " small { class: "secondary", "{help}" } }
                                input {
                                    inputmode: "decimal",
                                    value: "{values.read().get(key).cloned().unwrap_or_default()}",
                                    oninput: move |event| {
                                        values.write().insert(key, event.value());
                                    },
                                }
                                if let Some(problem) = problems.get(key) {
                                    small { class: "error", "{problem}" }
                                }
                            }
                        },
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
            button { class: "primary", disabled: !can_save, onclick: save,
                if saving() { "Saving…" } else { "Save changes" }
            }
        }
    }
}

/// `ids` with the item at `index` swapped one place up (`-1`) or down (`1`), or `None`
/// at the ends
fn moved(ids: &[i64], index: usize, step: isize) -> Option<Vec<i64>> {
    let target = index.checked_add_signed(step)?;
    if target >= ids.len() {
        return None;
    }
    let mut order = ids.to_vec();
    order.swap(index, target);
    Some(order)
}

fn channel_icon(kind: ChannelType) -> Icon {
    match kind {
        ChannelType::Text => Icon::Hash,
        ChannelType::Voice => Icon::Speaker,
    }
}

/// what a failed call says, for the page's status line
type Problem = Signal<Option<String>>;

#[component]
fn ChannelsPage(
    connection: Connection,
    channels: Channels,
    categories: Categories,
    members: Members,
) -> Element {
    let can_channels = connection.server.can("MANAGE_CHANNELS");
    let can_categories = connection.server.can("MANAGE_CATEGORIES");
    let can_permissions = connection.server.can("MANAGE_CHANNEL_PERMISSIONS");
    let problem: Problem = use_signal(|| None);
    let mut new_category = use_signal(String::new);
    let mut permissions_for = use_signal(|| None::<i64>);

    if let Some(channel) = permissions_for().and_then(|id| channels.read().get(&id).cloned()) {
        return rsx! {
            ChannelPermissionsEditor {
                key: "{channel.id}",
                connection,
                channel,
                members,
                on_back: move |_| permissions_for.set(None),
            }
        };
    }

    let mut ordered: Vec<Category> = categories.read().values().cloned().collect();
    ordered.sort_by_key(|category| (category.position, category.id));
    let category_ids: Vec<i64> = ordered.iter().map(|category| category.id).collect();

    let create_category = {
        let session = connection.session.clone();
        let mut problem = problem;
        move |_| {
            let name = new_category.read().trim().to_owned();
            let session = session.clone();
            problem.set(None);
            spawn(async move {
                match session.create_category(&name).await {
                    Ok(_) => new_category.set(String::new()),
                    Err(error) => problem.set(Some(error.to_string())),
                }
            });
        }
    };
    let category_name_ok = (1..=32).contains(&new_category.read().trim().chars().count());

    rsx! {
        header { class: "settings-header",
            div {
                h2 { "Channels" }
                p { class: "secondary", "Categories and their channels, in the order members see them." }
            }
        }
        if let Some(message) = problem() {
            p { class: "error", role: "alert", "{message}" }
        }
        for (index, category) in ordered.into_iter().enumerate() {
            CategoryCard {
                key: "{category.id}",
                connection: connection.clone(),
                channels,
                category,
                index,
                category_ids: category_ids.clone(),
                can_channels,
                can_categories,
                can_permissions,
                on_permissions: move |id| permissions_for.set(Some(id)),
                problem,
            }
        }
        if can_categories {
            section { class: "settings-card invite-form",
                h3 { "Create category" }
                div { class: "emoji-add",
                    label { class: "field emoji-name",
                        "Name"
                        input {
                            maxlength: "32",
                            value: "{new_category}",
                            oninput: move |event| new_category.set(event.value()),
                        }
                    }
                    button { class: "primary", disabled: !category_name_ok, onclick: create_category,
                        Svg { icon: Icon::Plus }
                        "Create category"
                    }
                }
            }
        }
    }
}

#[component]
fn CategoryCard(
    connection: Connection,
    channels: Channels,
    category: Category,
    index: usize,
    category_ids: Vec<i64>,
    can_channels: bool,
    can_categories: bool,
    can_permissions: bool,
    on_permissions: EventHandler<i64>,
    problem: Problem,
) -> Element {
    let mut renaming = use_signal(|| false);
    let mut name = use_signal(|| category.name.clone());
    let mut confirm_delete = use_signal(|| false);
    let mut new_kind = use_signal(|| ChannelType::Text);
    let mut new_name = use_signal(String::new);

    let mut inside: Vec<Channel> = channels
        .read()
        .values()
        .filter(|channel| channel.category_id == Some(category.id) && !channel.is_dm)
        .cloned()
        .collect();
    inside.sort_by_key(|channel| (channel.position, channel.id));
    let channel_ids: Vec<i64> = inside.iter().map(|channel| channel.id).collect();
    let category_id = category.id;

    // runs a call; a failure goes to the page's status line
    let run = move |call: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), accordance_api::Error>>>,
    >| {
        let mut problem = problem;
        problem.set(None);
        spawn(async move {
            if let Err(error) = call.await {
                problem.set(Some(error.to_string()));
            }
        });
    };
    let session = connection.session.clone();

    let move_category = {
        let session = session.clone();
        let ids = category_ids.clone();
        move |step: isize| {
            if let Some(order) = moved(&ids, index, step) {
                let session = session.clone();
                run(Box::pin(
                    async move { session.reorder_categories(&order).await },
                ));
            }
        }
    };
    let rename = {
        let session = session.clone();
        move |_| {
            let session = session.clone();
            let text = name.read().trim().to_owned();
            renaming.set(false);
            run(Box::pin(async move {
                session.rename_category(category_id, &text).await
            }));
        }
    };
    let delete = {
        let session = session.clone();
        move |_| {
            if !confirm_delete() {
                confirm_delete.set(true);
                return;
            }
            let session = session.clone();
            run(Box::pin(async move {
                session.delete_category(category_id).await
            }));
        }
    };
    let add_channel = {
        let session = session.clone();
        move |_| {
            let session = session.clone();
            let text = new_name.read().trim().to_owned();
            let kind = new_kind();
            new_name.set(String::new());
            run(Box::pin(async move {
                session
                    .create_channel(kind, &text, category_id)
                    .await
                    .map(|_| ())
            }));
        }
    };
    let rename_ok = (1..=32).contains(&name.read().trim().chars().count());
    let new_ok = (1..=27).contains(&new_name.read().trim().chars().count());

    rsx! {
        section { class: "settings-card",
            div { class: "list-row category-row",
                if renaming() {
                    input {
                        class: "list-main",
                        aria_label: "Category name",
                        maxlength: "32",
                        value: "{name}",
                        oninput: move |event| name.set(event.value()),
                    }
                    button { class: "quiet", onclick: move |_| renaming.set(false), "Cancel" }
                    button { class: "primary", disabled: !rename_ok, onclick: rename, "Save" }
                } else {
                    strong { class: "list-main category-name", "{category.name}" }
                    if can_categories {
                        button {
                            class: "icon-button",
                            aria_label: "Move {category.name} up",
                            title: "Move up",
                            disabled: index == 0,
                            onclick: {
                                let move_category = move_category.clone();
                                move |_| move_category(-1)
                            },
                            Svg { icon: Icon::ChevronUp }
                        }
                        button {
                            class: "icon-button",
                            aria_label: "Move {category.name} down",
                            title: "Move down",
                            disabled: index + 1 >= category_ids.len(),
                            onclick: {
                                let move_category = move_category.clone();
                                move |_| move_category(1)
                            },
                            Svg { icon: Icon::ChevronDown }
                        }
                        button { class: "quiet", onclick: move |_| renaming.set(true), "Rename" }
                        button {
                            class: if confirm_delete() { "danger-button" } else { "icon-button danger" },
                            aria_label: "Delete category {category.name}",
                            title: "Delete category and its channels",
                            onclick: delete,
                            Svg { icon: Icon::Trash }
                            if confirm_delete() { "Delete with its channels" }
                        }
                    }
                }
            }
            ul { class: "settings-list",
                for (position, channel) in inside.into_iter().enumerate() {
                    ChannelRow {
                        key: "{channel.id}",
                        connection: connection.clone(),
                        channel,
                        category_id,
                        position,
                        channel_ids: channel_ids.clone(),
                        can_channels,
                        can_permissions,
                        on_permissions,
                        problem,
                    }
                }
            }
            if can_channels {
                div { class: "add-member card-body",
                    SettingPicker {
                        label: "New channel type",
                        choices: vec![
                            ("TEXT".to_owned(), "Text".to_owned()),
                            ("VOICE".to_owned(), "Voice".to_owned()),
                        ],
                        current: if new_kind() == ChannelType::Voice { "VOICE" } else { "TEXT" },
                        on_change: move |value: String| {
                            new_kind.set(if value == "VOICE" { ChannelType::Voice } else { ChannelType::Text });
                        },
                    }
                    input {
                        aria_label: "New channel name in {category.name}",
                        placeholder: "Add a channel…",
                        maxlength: "27",
                        value: "{new_name}",
                        oninput: move |event| new_name.set(event.value()),
                    }
                    button { class: "quiet", disabled: !new_ok, onclick: add_channel,
                        Svg { icon: Icon::Plus }
                        "Add"
                    }
                }
            }
        }
    }
}

#[component]
fn ChannelRow(
    connection: Connection,
    channel: Channel,
    category_id: i64,
    position: usize,
    channel_ids: Vec<i64>,
    can_channels: bool,
    can_permissions: bool,
    on_permissions: EventHandler<i64>,
    problem: Problem,
) -> Element {
    let mut editing = use_signal(|| false);
    let mut confirm_delete = use_signal(|| false);
    let mut name = use_signal(|| channel.name.clone());
    let mut topic = use_signal(|| channel.topic.clone().unwrap_or_default());
    let mut private = use_signal(|| channel.private);
    let channel_id = channel.id;
    let session = connection.session.clone();

    let run = move |call: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), accordance_api::Error>>>,
    >| {
        let mut problem = problem;
        problem.set(None);
        spawn(async move {
            if let Err(error) = call.await {
                problem.set(Some(error.to_string()));
            }
        });
    };
    let move_channel = {
        let session = session.clone();
        let ids = channel_ids.clone();
        move |step: isize| {
            if let Some(order) = moved(&ids, position, step) {
                let session = session.clone();
                run(Box::pin(async move {
                    session.reorder_channels(category_id, &order).await
                }));
            }
        }
    };
    let save = {
        let session = session.clone();
        let original = channel.clone();
        move |_| {
            let session = session.clone();
            let new_name = name.read().trim().to_owned();
            let new_topic = topic.read().trim().to_owned();
            let new_private = private();
            let original = original.clone();
            editing.set(false);
            run(Box::pin(async move {
                let name = (new_name != original.name).then_some(new_name.as_str());
                let topic = (new_topic != original.topic.clone().unwrap_or_default())
                    .then_some((!new_topic.is_empty()).then_some(new_topic.as_str()));
                let private = (new_private != original.private).then_some(new_private);
                if name.is_none() && topic.is_none() && private.is_none() {
                    return Ok(());
                }
                session
                    .update_channel(channel_id, name, topic, private)
                    .await
            }));
        }
    };
    let delete = {
        let session = session.clone();
        move |_| {
            if !confirm_delete() {
                confirm_delete.set(true);
                return;
            }
            let session = session.clone();
            run(Box::pin(
                async move { session.delete_channel(channel_id).await },
            ));
        }
    };
    let name_ok = (2..=27).contains(&name.read().trim().chars().count());
    let topic_ok = topic.read().trim().chars().count() <= 128;

    rsx! {
        li { class: "list-row",
            span { class: "list-icon", Svg { icon: channel_icon(channel.kind) } }
            if editing() {
                span { class: "list-main channel-edit",
                    input {
                        aria_label: "Channel name",
                        maxlength: "27",
                        value: "{name}",
                        oninput: move |event| name.set(event.value()),
                    }
                    if channel.kind == ChannelType::Text {
                        input {
                            aria_label: "Topic",
                            placeholder: "Topic (optional)",
                            maxlength: "128",
                            value: "{topic}",
                            oninput: move |event| topic.set(event.value()),
                        }
                    }
                    Switch {
                        label: "Private: only roles and members given access see it",
                        checked: private(),
                        compact: true,
                        on_change: move |on| private.set(on),
                    }
                }
                button { class: "quiet", onclick: move |_| editing.set(false), "Cancel" }
                button { class: "primary", disabled: !name_ok || !topic_ok, onclick: save, "Save" }
            } else {
                span { class: "list-main",
                    strong { "{channel.name}" }
                    if let Some(text) = channel.topic.clone().filter(|text| !text.is_empty()) {
                        small { class: "secondary", "{text}" }
                    }
                }
                if channel.private {
                    span { class: "chip", "Private" }
                }
                if can_permissions {
                    button {
                        class: "quiet",
                        title: "Who can see and use this channel",
                        onclick: move |_| on_permissions.call(channel_id),
                        "Permissions"
                    }
                }
                if can_channels {
                    button {
                        class: "icon-button",
                        aria_label: "Move {channel.name} up",
                        title: "Move up",
                        disabled: position == 0,
                        onclick: {
                            let move_channel = move_channel.clone();
                            move |_| move_channel(-1)
                        },
                        Svg { icon: Icon::ChevronUp }
                    }
                    button {
                        class: "icon-button",
                        aria_label: "Move {channel.name} down",
                        title: "Move down",
                        disabled: position + 1 >= channel_ids.len(),
                        onclick: {
                            let move_channel = move_channel.clone();
                            move |_| move_channel(1)
                        },
                        Svg { icon: Icon::ChevronDown }
                    }
                    button { class: "quiet", onclick: move |_| editing.set(true), "Edit" }
                    button {
                        class: if confirm_delete() { "danger-button" } else { "icon-button danger" },
                        aria_label: "Delete channel {channel.name}",
                        title: "Delete channel",
                        onclick: delete,
                        Svg { icon: Icon::Trash }
                        if confirm_delete() { "Confirm delete" }
                    }
                }
            }
        }
    }
}

/// channel permissions: (name, label, voice channels only)
const CHANNEL_PERMISSIONS: &[(&str, &str, bool)] = &[
    ("VIEW_CHANNEL", "See the channel", false),
    ("SEND_MESSAGES", "Send messages", false),
    ("JOIN", "Join the call", true),
    ("SPEAK", "Speak", true),
    ("SHARE_SCREEN", "Share screen", true),
    ("WEBCAM", "Use a camera", true),
];

#[component]
fn ChannelPermissionsEditor(
    connection: Connection,
    channel: Channel,
    members: Members,
    on_back: EventHandler<()>,
) -> Element {
    let channel_id = channel.id;
    let session = connection.session.clone();
    let mut rows = use_resource(move || {
        let session = session.clone();
        async move {
            session
                .channel_permissions(channel_id)
                .await
                .map_err(|error| error.to_string())
        }
    });
    let mut adding = use_signal(String::new);
    let mut problem = use_signal(|| None::<String>);

    let roles: BTreeMap<i64, String> = connection
        .server
        .roles
        .iter()
        .filter(|role| role.id != OWNER_ROLE_ID)
        .map(|role| (role.id, role.name.clone()))
        .collect();
    let target_name = {
        let roles = roles.clone();
        move |target: OverrideTarget| match target {
            OverrideTarget::Role(id) => format!(
                "Role: {}",
                roles.get(&id).cloned().unwrap_or_else(|| format!("#{id}"))
            ),
            OverrideTarget::Member(id) => members
                .read()
                .get(&id)
                .map(|member| member.name.clone())
                .unwrap_or_else(|| format!("Member #{id}")),
        }
    };

    let current = rows.read().clone();
    let list = match current {
        None => return rsx! { p { class: "secondary", "Loading…" } },
        Some(Err(message)) => return rsx! { p { class: "error", role: "alert", "{message}" } },
        Some(Ok(list)) => list,
    };

    // each target's allowed permissions
    let mut targets: BTreeMap<OverrideTarget, Vec<String>> = BTreeMap::new();
    for row in &list {
        let target = match (row.role_id, row.user_id) {
            (Some(id), _) => OverrideTarget::Role(id),
            (_, Some(id)) => OverrideTarget::Member(id),
            _ => continue,
        };
        let allowed = targets.entry(target).or_default();
        if row.allow {
            allowed.push(row.permission.clone());
        }
    }
    let shown: Vec<(&str, &str)> = CHANNEL_PERMISSIONS
        .iter()
        .filter(|(_, _, voice_only)| channel.kind == ChannelType::Voice || !voice_only)
        .map(|(name, label, _)| (*name, *label))
        .collect();

    let add = {
        let session = connection.session.clone();
        move |_| {
            let choice = adding.read().clone();
            let target = if let Some(id) = choice.strip_prefix("role:") {
                id.parse().ok().map(OverrideTarget::Role)
            } else {
                choice
                    .strip_prefix("member:")
                    .and_then(|id| id.parse().ok())
                    .map(OverrideTarget::Member)
            };
            let Some(target) = target else { return };
            let session = session.clone();
            adding.set(String::new());
            problem.set(None);
            spawn(async move {
                match session
                    .set_channel_permissions(channel_id, target, &[], true)
                    .await
                {
                    Ok(()) => rows.restart(),
                    Err(error) => problem.set(Some(error.to_string())),
                }
            });
        }
    };

    rsx! {
        header { class: "settings-header",
            div {
                button {
                    class: "link-back",
                    onclick: move |_| on_back.call(()),
                    Svg { icon: Icon::ChevronLeft, size: 16 }
                    "Channels"
                }
                h2 {
                    Svg { icon: channel_icon(channel.kind) }
                    " {channel.name}"
                }
                if channel.private {
                    p { class: "secondary",
                        "Private: only the owner and the roles and members below with \"See the channel\" can find it, and they can do only what is ticked."
                    }
                } else {
                    // the server applies overrides to private channels only (as the
                    // reference does); a public channel follows everyone's role rights
                    p { class: "warning",
                        "This channel is public, so these settings do not apply yet: everyone uses it with their usual role rights. Make it private (Edit on the Channels page) for them to take effect."
                    }
                }
            }
        }
        if let Some(message) = problem() {
            p { class: "error", role: "alert", "{message}" }
        }
        if targets.is_empty() {
            p { class: "secondary", "No overrides: everyone's usual rights apply." }
        }
        for (target, allowed) in targets.clone() {
            OverrideCard {
                key: "{target:?}",
                connection: connection.clone(),
                channel_id,
                target,
                name: target_name.clone()(target),
                allowed,
                shown: shown.iter().map(|(name, label)| (name.to_string(), label.to_string())).collect::<Vec<_>>(),
                on_changed: move |_| rows.restart(),
            }
        }
        section { class: "settings-card add-member card-body",
            SettingPicker {
                label: "Role or member to add",
                choices: std::iter::once((String::new(), "Add a role or member…".to_owned()))
                    .chain(
                        roles
                            .iter()
                            .filter(|(id, _)| !targets.contains_key(&OverrideTarget::Role(**id)))
                            .map(|(id, name)| (format!("role:{id}"), format!("Role: {name}"))),
                    )
                    .chain(
                        members
                            .read()
                            .values()
                            .filter(|member| !targets.contains_key(&OverrideTarget::Member(member.id)))
                            .map(|member| (format!("member:{}", member.id), member.name.clone())),
                    )
                    .collect::<Vec<_>>(),
                current: adding(),
                on_change: move |value: String| adding.set(value),
            }
            button { class: "quiet", disabled: adding.read().is_empty(), onclick: add,
                Svg { icon: Icon::Plus }
                "Add"
            }
        }
    }
}

#[component]
fn OverrideCard(
    connection: Connection,
    channel_id: i64,
    target: OverrideTarget,
    name: String,
    allowed: Vec<String>,
    shown: Vec<(String, String)>,
    on_changed: EventHandler<()>,
) -> Element {
    let mut granted = use_signal(|| allowed.clone());
    let mut status = use_signal(|| None::<Result<&'static str, String>>);
    let changed = *granted.read() != allowed;

    let save = {
        let session = connection.session.clone();
        move |_| {
            let session = session.clone();
            let list = granted.read().clone();
            status.set(None);
            spawn(async move {
                match session
                    .set_channel_permissions(channel_id, target, &list, false)
                    .await
                {
                    Ok(()) => {
                        status.set(Some(Ok("Saved.")));
                        on_changed.call(());
                    }
                    Err(error) => status.set(Some(Err(error.to_string()))),
                }
            });
        }
    };
    let remove = {
        let session = connection.session.clone();
        move |_| {
            let session = session.clone();
            spawn(async move {
                match session.remove_channel_permissions(channel_id, target).await {
                    Ok(()) => on_changed.call(()),
                    Err(error) => status.set(Some(Err(error.to_string()))),
                }
            });
        }
    };

    rsx! {
        section { class: "settings-card",
            div { class: "list-row category-row",
                span { class: "list-icon",
                    Svg { icon: if matches!(target, OverrideTarget::Role(_)) { Icon::Shield } else { Icon::Users } }
                }
                strong { class: "list-main", "{name}" }
                button {
                    class: "quiet",
                    title: "Remove this override; their usual rights apply again",
                    onclick: remove,
                    "Remove"
                }
            }
            div { class: "permission-grid card-body",
                for (permission, label) in shown {
                    Switch {
                        key: "{permission}",
                        label,
                        checked: granted.read().contains(&permission),
                        compact: true,
                        on_change: move |on| {
                            let mut list = granted.write();
                            list.retain(|held| *held != permission);
                            if on {
                                list.push(permission.clone());
                            }
                        },
                    }
                }
            }
            div { class: "settings-actions card-body",
                match status() {
                    Some(Ok(message)) => rsx! { span { class: "secondary", role: "status", "{message}" } },
                    Some(Err(message)) => rsx! { span { class: "error", role: "alert", "{message}" } },
                    None => rsx! {},
                }
                button { class: "primary", disabled: !changed, onclick: save, "Save" }
            }
        }
    }
}

/// the server's own limits (`storageMaxAvatarSize`, `storageMaxBannerSize`) apply too;
/// this only stops an obviously wrong file before uploading it
const MAX_PROFILE_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

#[component]
fn ProfilePage(
    connection: Connection,
    members: Members,
    on_edit_profile: EventHandler<()>,
) -> Element {
    let own_id = connection.server.own_user_id;
    let me = members.read().get(&own_id).cloned();
    let url = |file: Option<&accordance_api::types::MessageFile>| {
        file.map(|file| connection.session.message_file_url(file))
    };
    let name = me.as_ref().map(|me| me.name.clone()).unwrap_or_default();
    let avatar_url = url(me.as_ref().and_then(|me| me.avatar.as_ref()));
    let banner_url = url(me.as_ref().and_then(|me| me.banner.as_ref()));
    let can_set = connection.server.can("SET_PROFILE_IMAGE");
    let mut busy = use_signal(|| false);
    let mut problem = use_signal(|| None::<String>);

    // uploads a picked image (or removes one) as the photo or the background; the
    // server's user update then refreshes everyone's view, this page included
    let change = {
        let session = connection.session.clone();
        move |picked: Option<PickedFile>, banner: bool| {
            let session = session.clone();
            busy.set(true);
            problem.set(None);
            spawn(async move {
                let result = async {
                    let id = match picked {
                        Some(file) => Some(
                            session
                                .upload_file(&file.name, file.bytes)
                                .await
                                .map_err(|e| e.to_string())?,
                        ),
                        None => None,
                    };
                    session
                        .change_profile_image(id.as_deref(), banner)
                        .await
                        .map_err(|e| e.to_string())
                }
                .await;
                busy.set(false);
                if let Err(message) = result {
                    problem.set(Some(message));
                }
            });
        }
    };

    let preview_style = banner_url
        .as_ref()
        .map(|url| format!("--banner: url(\"{}\")", url.replace('"', "%22")))
        .unwrap_or_default();
    let has_avatar = avatar_url.is_some();
    let has_banner = banner_url.is_some();

    rsx! {
        header { class: "settings-header",
            div {
                h2 { "Profile" }
                p { class: "secondary", "Your name, photo and background. In a voice call your background fills your tile, with your photo in the middle." }
            }
        }
        div {
            class: if has_banner { "tile with-banner profile-preview" } else { "tile profile-preview" },
            style: "{preview_style}",
            crate::voice::Avatar { user_id: own_id, name: name.clone(), url: avatar_url, size: "large" }
            span { class: "tile-name", span { class: "tile-name-text", "{name}" } }
        }
        if let Some(message) = problem() {
            p { class: "error", role: "alert", "{message}" }
        }
        section { class: "settings-card",
            div { class: "list-row",
                span { class: "list-main",
                    strong { "Display name" }
                    small { class: "secondary", "{name}" }
                }
                button { class: "quiet", onclick: move |_| on_edit_profile.call(()), "Edit" }
            }
            if can_set {
                div { class: "list-row",
                    span { class: "list-main",
                        strong { "Photo" }
                        small { class: "secondary", "A square picture works best." }
                    }
                    FilePicker {
                        class: "quiet file-button",
                        title: "Choose a profile photo",
                        kind: IMAGE,
                        max_bytes: MAX_PROFILE_IMAGE_BYTES,
                        disabled: busy(),
                        on_pick: {
                            let mut change = change.clone();
                            move |picked: Result<PickedFile, String>| match picked {
                                Ok(file) => change(Some(file), false),
                                Err(message) => problem.set(Some(message)),
                            }
                        },
                        "Change photo"
                    }
                    if has_avatar {
                        button {
                            class: "quiet",
                            disabled: busy(),
                            onclick: {
                                let mut change = change.clone();
                                move |_| change(None, false)
                            },
                            "Remove"
                        }
                    }
                }
                div { class: "list-row",
                    span { class: "list-main",
                        strong { "Background" }
                        small { class: "secondary", "A wide picture; it is darkened a little so names stay readable." }
                    }
                    FilePicker {
                        class: "quiet file-button",
                        title: "Choose a profile background",
                        kind: IMAGE,
                        max_bytes: MAX_PROFILE_IMAGE_BYTES,
                        disabled: busy(),
                        on_pick: {
                            let mut change = change.clone();
                            move |picked: Result<PickedFile, String>| match picked {
                                Ok(file) => change(Some(file), true),
                                Err(message) => problem.set(Some(message)),
                            }
                        },
                        "Change background"
                    }
                    if has_banner {
                        button {
                            class: "quiet",
                            disabled: busy(),
                            onclick: {
                                let mut change = change.clone();
                                move |_| change(None, true)
                            },
                            "Remove"
                        }
                    }
                }
            } else {
                p { class: "secondary card-body", "Your role cannot change profile pictures on this server." }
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
    fn time_ago_reads_naturally() {
        let now = 10_000_000_000;
        assert_eq!(time_ago(now - 5_000, now), "just now");
        assert_eq!(time_ago(now - 60_000, now), "1 minute ago");
        assert_eq!(time_ago(now - 3 * 3_600_000, now), "3 hours ago");
        assert_eq!(time_ago(now - 2 * 86_400_000, now), "2 days ago");
    }

    #[test]
    fn emoji_names_from_files_and_typing() {
        assert_eq!(emoji_name("Party Parrot.gif"), "party_parrot");
        assert_eq!(emoji_name("  cool--cat!!.png "), "cool_cat");
        assert_eq!(emoji_name("ok"), "ok");
        assert_eq!(emoji_name("ü.png"), "");
    }

    #[test]
    fn storage_values_round_trip() {
        let mib = StorageKind::Size {
            unit: MIB,
            name: "MiB",
            max: Some(2048.0),
            min: 1.0,
            zero_is_unlimited: false,
        };
        assert_eq!(storage_display(mib, &Value::from(10_485_760)), "10");
        assert_eq!(storage_value(mib, "10"), Ok(Value::from(10_485_760)));
        assert!(storage_value(mib, "0.5").is_err());
        assert!(storage_value(mib, "abc").is_err());
        let hours = StorageKind::Whole {
            scale: 3600,
            min: 0,
            max: 168,
            suffix: "h",
        };
        assert_eq!(storage_display(hours, &Value::from(86_400)), "24");
        assert_eq!(storage_value(hours, "24"), Ok(Value::from(86_400)));
        assert!(storage_value(hours, "200").is_err());
        assert_eq!(human_size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn moving_items() {
        assert_eq!(moved(&[1, 2, 3], 1, -1), Some(vec![2, 1, 3]));
        assert_eq!(moved(&[1, 2, 3], 1, 1), Some(vec![1, 3, 2]));
        assert_eq!(moved(&[1, 2, 3], 0, -1), None);
        assert_eq!(moved(&[1, 2, 3], 2, 1), None);
    }

    #[test]
    fn custom_codes() {
        assert!(valid_code("friends-2026"));
        assert!(!valid_code("abc"));
        assert!(!valid_code("has space"));
    }
}

#[component]
fn MicPreview() -> Element {
    let preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let mut clip = use_signal(|| None::<voice_engine::MicTest>);
    let mut task = use_signal(|| None::<dioxus::core::Task>);
    let mut status = use_signal(|| "");
    let busy = task.read().is_some();
    let ready = clip.read().is_some();
    let mut play = move |processed: bool| {
        if task.peek().is_some() {
            return;
        }
        let Some(recording) = clip.write().take() else {
            return;
        };
        let output = preferences.peek().output_device.clone();
        status.set(if processed {
            "Playing processed audio…"
        } else {
            "Playing raw audio…"
        });
        task.set(Some(spawn(async move {
            let ok = recording.play(processed, output).await;
            clip.set(Some(recording));
            status.set(if ok {
                ""
            } else {
                "Couldn’t play the clip. Check your speaker selection."
            });
            task.set(None);
        })));
    };
    rsx! {
        p { class: "secondary card-body",
            "Record five seconds locally. Compare the original with noise cancellation, gates and dynamics as set when you recorded. Echo cancellation and automatic gain are excluded."
        }
        div { class: "card-body settings-actions",
            button { class: "quiet", disabled: busy,
                onclick: move |_| {
                    if task.peek().is_some() { return; }
                    let prefs = preferences.peek();
                    let input = prefs.input_device.clone();
                    let settings = prefs.microphone;
                    let dynamics = prefs.microphone_dynamics;
                    clip.set(None);
                    status.set("Recording… Speak for five seconds.");
                    task.set(Some(spawn(async move {
                        let result = voice_engine::MicTest::record(input, settings, dynamics).await;
                        status.set(if result.is_some() {
                            "Ready. Closing Audio deletes the clip."
                        } else {
                            "Couldn’t record. Check microphone access, selected input and audio processing support."
                        });
                        clip.set(result);
                        task.set(None);
                    })));
                },
                if ready { "Record again" } else { "Record 5 seconds" }
            }
            if ready {
                button { class: "quiet", onclick: move |_| play(false), "Play raw" }
                button { class: "quiet", onclick: move |_| play(true), "Play processed" }
            }
            if busy || ready {
                button { class: "quiet", onclick: move |_| {
                    let active = task.write().take();
                    if let Some(active) = active {
                        active.cancel();
                    }
                    clip.set(None);
                    status.set("");
                }, "Discard" }
            }
        }
        if !status().is_empty() {
            p { class: "secondary card-body", role: "status", "{status}" }
        }
    }
}
