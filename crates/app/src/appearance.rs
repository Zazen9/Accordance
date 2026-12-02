//! Local theme settings with a thumbnail and selection indicator for each palette.
//! A choice applies at once (the root element's `data-theme`) and is saved locally.

use crate::{
    icons::{Icon, Svg},
    prefs::{Preferences, Theme},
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
        // light on the left, dark on the right, split by the CSS
        Theme::System => {
            "--t-side: #e4e8f1; --t-panel: #fffdf9; --t-line: #c7c4ba; --t-accent: #2e518b; --t-text: #535b6a"
        }
    }
}

#[component]
pub fn AppearancePage() -> Element {
    let mut preferences = use_context::<Signal<Preferences>>();
    let chosen = preferences.read().theme;

    rsx! {
        section { class: "appearance-settings", aria_label: "Appearance",
            h2 { "Appearance" }
            p { class: "secondary", "Your theme is saved on this device." }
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
                "Reset appearance"
            }
            div { class: "live-preview",
                h3 { "Live preview" }
                div { class: "preview-card",
                    div { class: "preview-header",
                        Svg { icon: Icon::Hash, size: 16 }
                        "build-log"
                    }
                    div { class: "preview-body", aria_hidden: "true",
                        div { class: "preview-row",
                            span { class: "preview-dot accent" }
                            span { class: "preview-lines",
                                span { class: "line short" }
                                span { class: "line" }
                            }
                        }
                        div { class: "preview-row",
                            span { class: "preview-dot presence" }
                            span { class: "preview-lines",
                                span { class: "line short" }
                                span { class: "line mid" }
                            }
                        }
                    }
                }
            }
        }
    }
}
