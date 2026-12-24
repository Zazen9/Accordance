//! Shared form controls and dialogs for the desktop and web clients.
use crate::icons::{Icon, Svg};
use dioxus::prelude::*;
use voice_engine::AudioDevice;

/// a dialog over the workspace; Escape or the close button dismisses it
#[component]
pub(crate) fn Modal(title: &'static str, on_close: EventHandler<()>, children: Element) -> Element {
    crate::escape::use_escape(on_close);

    rsx! {
        div {
            class: "backdrop",
            div { class: "dialog", role: "dialog", aria_modal: "true", aria_label: title,
                div { class: "dialog-header",
                    h2 { "{title}" }
                    button {
                        class: "icon-button",
                        r#type: "button",
                        aria_label: "Close",
                        autofocus: true,
                        onclick: move |_| on_close.call(()),
                        Svg { icon: Icon::Close }
                    }
                }
                div { class: "dialog-body", {children} }
            }
        }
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
            span { class: "switch-text",
                if compact { span { "{label}" } } else { strong { "{label}" } }
                if !help.is_empty() {
                    small { class: "secondary", "{help}" }
                }
                if !supported && cfg!(target_arch = "wasm32") {
                    small { class: "secondary", "Unavailable in this browser" }
                }
            }
            span { class: "switch-state", aria_hidden: "true",
                if checked { "On" } else { "Off" }
            }
        }
    }
}

/// A choice of microphone or speakers, including any saved device that is unavailable.
#[component]
pub(crate) fn DevicePicker(
    label: &'static str,
    devices: Option<Vec<AudioDevice>>,
    selected: Option<String>,
    disabled: bool,
    on_change: EventHandler<Option<String>>,
) -> Element {
    let loaded = devices.is_some();
    let devices = devices.unwrap_or_default();
    let current = selected.unwrap_or_default();
    let mut choices = Vec::with_capacity(devices.len() + 2);
    choices.push((String::new(), "System default".to_owned()));
    if !current.is_empty() && !devices.iter().any(|device| device.id == current) {
        let label = if loaded {
            "Saved device (unavailable)"
        } else {
            "Saved device"
        };
        choices.push((current.clone(), label.to_owned()));
    }
    choices.extend(devices.into_iter().map(|device| (device.id, device.name)));

    rsx! {
        SettingPicker {
            label,
            choices,
            current,
            disabled,
            on_change: move |id: String| on_change.call((!id.is_empty()).then_some(id)),
        }
    }
}

/// Both renderers expose the same value and change callback. Blitz needs
/// buttons because it does not implement the HTML select element.
#[component]
pub(crate) fn SettingPicker(
    label: &'static str,
    choices: Vec<(String, String)>,
    current: String,
    #[props(default)] disabled: bool,
    on_change: EventHandler<String>,
) -> Element {
    #[cfg(all(
        feature = "native",
        not(feature = "desktop"),
        not(target_arch = "wasm32")
    ))]
    {
        let mut open = use_signal(|| false);
        let selected = choices.iter().find(|(id, _)| id == &current);
        let selected_name = selected.map_or("", |(_, name)| name.as_str());

        rsx! {
            div { class: "field", role: "group", aria_label: label,
                span { "{label}" }
                button {
                    class: "setting-menu",
                    r#type: "button",
                    disabled,
                    aria_expanded: open() && !disabled,
                    onclick: move |_| {
                        if !disabled {
                            open.toggle();
                        }
                    },
                    span { "{selected_name}" }
                    Svg { icon: Icon::ChevronDown, size: 16 }
                }
                if open() && !disabled {
                    PickerOptions {
                        choices, current,
                        on_close: move |_| open.set(false),
                        on_change,
                    }
                }
            }
        }
    }

    #[cfg(not(all(
        feature = "native",
        not(feature = "desktop"),
        not(target_arch = "wasm32")
    )))]
    rsx! {
        label { class: "field",
            "{label}"
            select {
                disabled,
                value: "{current}",
                onchange: move |event| on_change.call(event.value()),
                for (id, name) in choices {
                    option { key: "{id}", value: "{id}", selected: id == current, "{name}" }
                }
            }
        }
    }
}

// Register Escape only while the list is open, above the surrounding dialog.
#[cfg(all(
    feature = "native",
    not(feature = "desktop"),
    not(target_arch = "wasm32")
))]
#[component]
fn PickerOptions(
    choices: Vec<(String, String)>,
    current: String,
    on_close: EventHandler<()>,
    on_change: EventHandler<String>,
) -> Element {
    crate::escape::use_escape(on_close);
    rsx! {
        div { class: "setting-options",
            for (id, name) in choices {
                button {
                    key: "{id}",
                    r#type: "button",
                    aria_pressed: id == current,
                    onclick: move |_| {
                        on_close.call(());
                        on_change.call(id.clone());
                    },
                    "{name}"
                }
            }
        }
    }
}
