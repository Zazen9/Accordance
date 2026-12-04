//! Local theme settings with a thumbnail and selection indicator for each palette.
//! A choice applies at once (through `data-theme`) and is saved locally.

use crate::{
    icons::{Icon, Svg},
    prefs::{ChatFont, ChatTextSize, Preferences, Theme},
};
use dioxus::prelude::*;

#[component]
pub fn AppearancePage() -> Element {
    let mut preferences = use_context::<Signal<Preferences>>();
    let current = preferences.read();
    let chosen = current.theme;
    let font = current.chat_font;
    let size = current.chat_text_size;
    let chat_style = current.chat_style();
    drop(current);

    rsx! {
        section { class: "appearance-settings", aria_label: "Appearance",
            h2 { "Appearance" }
            p { class: "secondary", "Appearance settings are saved on this device." }
            div { class: "theme-list", role: "radiogroup", aria_label: "Theme",
                for theme in Theme::ALL {
                    button {
                        key: "{theme.attribute()}",
                        class: if theme == chosen { "theme-card selected" } else { "theme-card" },
                        role: "radio",
                        aria_checked: theme == chosen,
                        onclick: move |_| {
                            let mut current = preferences.write();
                            current.theme = theme;
                            current.save();
                        },
                        span {
                            class: if theme == Theme::System { "thumb system" } else { "thumb" },
                            "data-theme": theme.attribute(),
                            aria_hidden: "true",
                            for palette in if theme == Theme::System { &[Theme::Parchment, Theme::Ink][..] } else { std::slice::from_ref(&theme) } {
                                span { class: "thumb-workspace", key: "{palette.attribute()}",
                                    "data-theme": palette.attribute(),
                                    span { class: "thumb-side",
                                        span { class: "thumb-bar" }
                                        span { class: "thumb-bar accent" }
                                        span { class: "thumb-bar" }
                                    }
                                    span { class: "thumb-main",
                                        span { class: "thumb-header" }
                                        span { class: "thumb-bar long" }
                                        span { class: "thumb-bar" }
                                        span { class: "thumb-composer" }
                                    }
                                }
                            }
                        }
                        span { class: "theme-name", "{theme.name()}" }
                        if theme == chosen {
                            Svg { icon: Icon::Check }
                        }
                    }
                }
            }
            button {
                class: "quiet",
                disabled: chosen == Theme::default(),
                onclick: move |_| {
                    let mut current = preferences.write();
                    current.theme = Theme::default();
                    current.save();
                },
                "Reset theme"
            }
            div { class: "chat-appearance",
                label { class: "field",
                    "Chat font"
                    select {
                        value: font.name(),
                        onchange: move |event| {
                            if let Some(font) = ChatFont::ALL.into_iter().find(|font| font.name() == event.value()) {
                                let mut current = preferences.write();
                                current.chat_font = font;
                                current.save();
                            }
                        },
                        for choice in ChatFont::ALL {
                            option { value: choice.name(), selected: font == choice, "{choice.name()}" }
                        }
                    }
                }
                label { class: "field",
                    "Chat text size"
                    select {
                        value: size.name(),
                        onchange: move |event| {
                            if let Some(size) = ChatTextSize::ALL.into_iter().find(|size| size.name() == event.value()) {
                                let mut current = preferences.write();
                                current.chat_text_size = size;
                                current.save();
                            }
                        },
                        for choice in ChatTextSize::ALL {
                            option { value: choice.name(), selected: size == choice, "{choice.name()}" }
                        }
                    }
                }
            }
            div { class: "live-preview",
                h3 { "Live preview" }
                div { class: "preview-card",
                    div { class: "preview-header",
                        Svg { icon: Icon::Hash, size: 16 }
                        "build-log"
                    }
                    p { class: "chat-font-preview", style: chat_style,
                        "I’ll post the latest build in channel #1. Let me know how it looks."
                    }
                }
            }
        }
    }
}
