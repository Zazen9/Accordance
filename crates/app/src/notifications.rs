use crate::{
    Connection,
    icons::{Icon, Svg},
    prefs::Preferences,
    sleep,
};
use accordance_api::Session;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Conversation {
    Channel(i64),
    DirectMessage(i64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NotificationPreferences {
    pub cooldown_minutes: u8,
    muted: BTreeMap<String, MutedConversations>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct MutedConversations {
    channels: BTreeSet<i64>,
    direct_messages: BTreeSet<i64>,
}

impl NotificationPreferences {
    pub const COOLDOWN_CHOICES: [u8; 5] = [0, 2, 3, 4, 5];

    pub fn is_muted(&self, scope: &str, conversation: Conversation) -> bool {
        self.muted
            .get(scope)
            .is_some_and(|muted| match conversation {
                Conversation::Channel(id) => muted.channels.contains(&id),
                Conversation::DirectMessage(id) => muted.direct_messages.contains(&id),
            })
    }

    fn toggle_mute(&mut self, scope: &str, conversation: Conversation) {
        let muted = self.muted.entry(scope.to_owned()).or_default();
        let (ids, id) = match conversation {
            Conversation::Channel(id) => (&mut muted.channels, id),
            Conversation::DirectMessage(id) => (&mut muted.direct_messages, id),
        };
        if !ids.remove(&id) {
            ids.insert(id);
        }
        if muted.channels.is_empty() && muted.direct_messages.is_empty() {
            self.muted.remove(scope);
        }
    }

    #[cfg(any(
        test,
        target_arch = "wasm32",
        all(feature = "native", any(target_os = "linux", windows))
    ))]
    fn can_alert(&self, last_alert: Option<Duration>) -> bool {
        last_alert.is_none_or(|elapsed| {
            elapsed >= Duration::from_secs(u64::from(self.cooldown_minutes.min(5)) * 60)
        })
    }
}

#[derive(Clone, Copy)]
pub enum AlertKind {
    DirectMessage,
    Mention,
}

impl AlertKind {
    #[cfg(any(
        target_arch = "wasm32",
        all(feature = "native", any(target_os = "linux", windows))
    ))]
    pub fn title(self) -> &'static str {
        match self {
            Self::DirectMessage => "New direct message",
            Self::Mention => "You were mentioned",
        }
    }
}

#[derive(Default)]
pub struct ChatAlerts {
    #[cfg(all(feature = "native", any(target_os = "linux", windows)))]
    last_alert: Option<std::time::Instant>,
    #[cfg(target_arch = "wasm32")]
    last_alert: Option<i64>,
}

impl ChatAlerts {
    pub fn show(
        &mut self,
        preferences: Signal<Preferences>,
        scope: &str,
        conversation: Conversation,
        kind: AlertKind,
    ) {
        #[cfg(any(
            target_arch = "wasm32",
            all(feature = "native", any(target_os = "linux", windows))
        ))]
        {
            if is_focused() {
                return;
            }
            #[cfg(all(feature = "native", any(target_os = "linux", windows)))]
            let elapsed = self.last_alert.map(|at| at.elapsed());
            #[cfg(target_arch = "wasm32")]
            let elapsed = self.last_alert.map(|at| {
                Duration::from_millis(crate::now_millis().saturating_sub(at).max(0) as u64)
            });
            let allowed = {
                let preferences = preferences.peek();
                !preferences.notifications.is_muted(scope, conversation)
                    && preferences.notifications.can_alert(elapsed)
            };
            if !allowed {
                return;
            }
            #[cfg(all(feature = "native", any(target_os = "linux", windows)))]
            {
                crate::tray::notify_chat(kind);
                self.last_alert = Some(std::time::Instant::now());
            }
            #[cfg(target_arch = "wasm32")]
            if browser_notifications_supported()
                && web_sys::Notification::permission() == web_sys::NotificationPermission::Granted
            {
                let options = web_sys::NotificationOptions::new();
                options.set_tag("accordance-chat");
                if web_sys::Notification::new_with_options(kind.title(), &options).is_ok() {
                    self.last_alert = Some(crate::now_millis());
                }
            }
        }
        #[cfg(not(any(
            target_arch = "wasm32",
            all(feature = "native", any(target_os = "linux", windows))
        )))]
        let _ = (preferences, scope, conversation, kind);
    }
}

#[cfg(target_arch = "wasm32")]
fn browser_notifications_supported() -> bool {
    web_sys::window().is_some_and(|window| {
        window.is_secure_context()
            && js_sys::Reflect::has(&window, &"Notification".into()).unwrap_or(false)
    })
}

#[cfg(target_arch = "wasm32")]
#[component]
pub fn BrowserNotificationSetting() -> Element {
    use web_sys::{Notification, NotificationPermission};

    let supported = browser_notifications_supported();
    let mut permission = use_signal(|| supported.then(Notification::permission));
    if !supported {
        return rsx! { p { class: "secondary", "Browser notifications are unavailable here." } };
    }
    rsx! {
        match permission() {
            Some(NotificationPermission::Granted) => rsx! {
                p { class: "secondary", "Browser notifications are enabled. You can revoke access in your browser’s site settings." }
            },
            Some(NotificationPermission::Denied) => rsx! {
                p { class: "secondary", "Notifications are blocked in your browser’s site settings." }
            },
            _ => rsx! {
                button { r#type: "button",
                    onclick: move |_| {
                        if let Ok(request) = Notification::request_permission() {
                            spawn(async move {
                                let _ = wasm_bindgen_futures::JsFuture::from(request).await;
                                permission.set(Some(Notification::permission()));
                            });
                        }
                    },
                    "Enable browser notifications"
                }
            },
        }
    }
}

pub fn scope(connection: &Connection) -> String {
    let server = connection
        .server
        .server_id
        .as_deref()
        .unwrap_or_else(|| connection.session.server().as_str());
    format!("{server}/{}", connection.server.own_user_id)
}

#[cfg(not(target_arch = "wasm32"))]
static FOCUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(all(
    not(target_arch = "wasm32"),
    any(feature = "desktop", feature = "native")
))]
pub fn set_focused(focused: bool) {
    FOCUSED.store(focused, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_focused() -> bool {
    #[cfg(target_arch = "wasm32")]
    return web_sys::window()
        .and_then(|window| window.document())
        .is_some_and(|document| !document.hidden() && document.has_focus().unwrap_or(false));

    #[cfg(not(target_arch = "wasm32"))]
    FOCUSED.load(std::sync::atomic::Ordering::Relaxed)
}

pub type UnreadCounts = BTreeMap<i64, u64>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadState {
    channel_id: i64,
    count: u64,
}

/// Only acknowledge while actually viewing a focused chat. A single task
/// coalesces bursts and waits for the server's absolute read-state updates.
pub fn use_unread_counts(
    session: Session,
    initial: &UnreadCounts,
    active_chat: Memo<Option<i64>>,
) -> (Signal<UnreadCounts>, Signal<bool>) {
    let mut counts = use_signal(|| initial.clone());
    let mut focused = use_signal(is_focused);
    let mut subscription_ready = use_signal(|| false);
    use_future({
        let session = session.clone();
        move || {
            let session = session.clone();
            async move {
                let Ok(mut updates) = session.on_read_state_updated() else {
                    return;
                };
                subscription_ready.set(updates.wait_started().await);
                while let Some(update) = updates.next_as::<ReadState>().await {
                    let Ok(ReadState { channel_id, count }) = update else {
                        continue;
                    };
                    if counts.peek().get(&channel_id).copied().unwrap_or_default() == count {
                        continue;
                    }
                    if count == 0 {
                        counts.write().remove(&channel_id);
                    } else {
                        counts.write().insert(channel_id, count);
                    }
                }
                subscription_ready.set(false);
            }
        }
    });
    use_future(move || {
        let session = session.clone();
        async move {
            loop {
                let now_focused = is_focused();
                if *focused.peek() != now_focused {
                    focused.set(now_focused);
                }
                let active = *active_chat.peek();
                let unread_chat = active.filter(|id| counts.peek().get(id).is_some_and(|n| *n > 0));
                let ready = *subscription_ready.peek();
                if now_focused
                    && ready
                    && let Some(channel_id) = unread_chat
                {
                    let result = session.mark_channel_read(channel_id).await;
                    sleep(Duration::from_secs(if result.is_ok() { 1 } else { 3 })).await;
                } else {
                    sleep(Duration::from_millis(250)).await;
                }
            }
        }
    });

    (counts, focused)
}

#[component]
pub fn ChatIndicator(muted: bool, count: u64) -> Element {
    let display = if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    };
    rsx! {
        if muted {
            span { class: "chat-muted", title: "Muted", aria_label: "Muted",
                Svg { icon: Icon::BellOff, size: 15 }
            }
        } else if count > 0 {
            span { class: "chat-unread", title: "{count} unread messages", aria_label: "{count} unread messages", "{display}" }
        }
    }
}

#[component]
pub fn MuteChat(scope: String, conversation: Conversation) -> Element {
    let mut preferences = use_context::<Signal<Preferences>>();
    let muted = preferences
        .read()
        .notifications
        .is_muted(&scope, conversation);
    let label = if muted { "Unmute chat" } else { "Mute chat" };
    rsx! {
        button {
            class: if muted { "icon-button chat-mute selected" } else { "icon-button chat-mute" },
            r#type: "button",
            aria_label: label,
            title: label,
            onclick: move |_| {
                preferences.write().notifications.toggle_mute(&scope, conversation);
                preferences().save();
            },
            Svg { icon: if muted { Icon::BellOff } else { Icon::Bell } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutes_are_scoped_to_the_account_and_conversation_type() {
        let mut prefs = NotificationPreferences::default();
        let dm = Conversation::DirectMessage(42);
        prefs.toggle_mute("server/10", dm);
        assert!(prefs.is_muted("server/10", dm));
        assert!(!prefs.is_muted("server/11", dm));
        assert!(!prefs.is_muted("server/10", Conversation::Channel(42)));
        prefs.toggle_mute("server/10", dm);
        assert_eq!(prefs, NotificationPreferences::default());
    }

    #[test]
    fn cooldown_allows_the_first_alert_and_reopens_at_the_selected_interval() {
        let prefs = NotificationPreferences {
            cooldown_minutes: 2,
            ..Default::default()
        };
        assert!(prefs.can_alert(None));
        assert!(!prefs.can_alert(Some(Duration::from_secs(119))));
        assert!(prefs.can_alert(Some(Duration::from_secs(120))));
        assert!(NotificationPreferences::default().can_alert(Some(Duration::ZERO)));
    }
}
