//! Local theme settings with a thumbnail and selection indicator for each palette.
//! A choice applies at once (through `data-theme`) and is saved locally.

use crate::{
    icons::{Icon, Svg},
    prefs::{ChatFont, ChatTextSize, Preferences, Theme},
};
use dioxus::prelude::*;

/// the thumbnail's colours: sidebar, panel, line, accent, secondary (the tokens in
/// `assets/main.css`)
fn swatch(theme: Theme) -> &'static str {
    match theme {
        Theme::Sapphire => {
            "--t-side: #131f3c; --t-panel: #162447; --t-line: #34486b; --t-accent: #a5bbff; --t-text: #b5c4de"
        }
        Theme::Ink => {
            "--t-side: #20252e; --t-panel: #262d38; --t-line: #485467; --t-accent: #ccd9f8; --t-text: #b9c2d0"
        }
        Theme::Parchment => {
            "--t-side: #f1ede3; --t-panel: #fffdf9; --t-line: #c7c4ba; --t-accent: #2e518b; --t-text: #535b6a"
        }
        Theme::Pearl => {
            "--t-side: linear-gradient(160deg, #f3ebf3, #e6ebf7, #e6f2ef, #f5ede6); --t-panel: linear-gradient(135deg, #fbf5ee, #f7edf4, #eaf0fb, #ebf7f3, #faf2f5); --t-line: #c3bdd0; --t-accent: linear-gradient(100deg, #6a4591, #46519a, #2f6080); --t-text: #545368"
        }
        Theme::RoseOpal => {
            "--t-side: linear-gradient(160deg, #fbe6e2, #f6dfea, #e9e2f6, #f9ebe2); --t-panel: linear-gradient(135deg, #fef3ea, #fce5ea, #f3e4f6, #e5edfa, #fdf0e9); --t-line: #d3b6c1; --t-accent: linear-gradient(100deg, #a33a58, #8a2f6e, #5f3f92); --t-text: #64495a"
        }
        Theme::Abalone => {
            "--t-side: linear-gradient(160deg, #103139, #14404a, #203557, #302b58); --t-panel: linear-gradient(135deg, #0b2329, #103740, #1a2d4b, #2c2650, #11383a); --t-line: #3c6674; --t-accent: linear-gradient(100deg, #8ff0cf, #8fd0f2, #c9b4fa); --t-text: #b3d0d2"
        }
        Theme::BlackPearl => {
            "--t-side: linear-gradient(160deg, #1a1a24, #242136, #1b2d33, #2b2230); --t-panel: linear-gradient(135deg, #121219, #1e1b2a, #17262c, #291e2c, #14141b); --t-line: #4b4b60; --t-accent: linear-gradient(100deg, #f0d2e2, #cfcff6, #bfe6e2); --t-text: #bcb9ca"
        }
        Theme::Dusk => {
            "--t-side: linear-gradient(160deg, #1d1b47, #35215c, #4f2558); --t-panel: linear-gradient(135deg, #17163c, #2b1c50, #481f52, #5a2444, #512e32); --t-line: #68508a; --t-accent: linear-gradient(100deg, #ffd08a, #ffab94, #f7a3cd); --t-text: #d7c0da"
        }
        // light on the left, dark on the right, split by the CSS
        Theme::System => {
            "--t-side: #e4e8f1; --t-panel: #fffdf9; --t-line: #c7c4ba; --t-accent: #2e518b; --t-text: #535b6a"
        }
    }
}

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
                            style: swatch(theme),
                            aria_hidden: "true",
                            span { class: "thumb-side",
                                span { class: "thumb-bar accent" }
                                span { class: "thumb-bar" }
                            }
                            span { class: "thumb-main",
                                span { class: "thumb-bar long" }
                                span { class: "thumb-bar" }
                                span { class: "thumb-bar" }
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
