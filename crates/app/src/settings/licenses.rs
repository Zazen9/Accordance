//! Shared About viewer. Only lay out the selected page, even for the full Rust inventory.

use crate::controls::SettingPicker;
use dioxus::prelude::*;

macro_rules! notice {
    ($label:literal, $file:literal) => {
        ($label, include_str!(concat!("../../../../", $file)))
    };
}

#[rustfmt::skip]
const NOTICES: &[(&str, &str)] = &[
    notice!("Accordance · GNU GPL version 3 only", "LICENSE"),
    notice!("mediasoup server · ISC", "licenses/mediasoup.txt"),
    notice!("mediasoup-client, sdp-transform and H.264 signaling · ISC and MIT", "crates/mediasoup-signaling/NOTICE"),
    notice!("Silero VAD · MIT", "crates/speech-gate/SILERO-LICENSE"),
    notice!("nnnoiseless / RNNoise · BSD", "licenses/nnnoiseless.txt"),
    #[cfg(not(target_arch = "wasm32"))]
    notice!("GigaEdge Enhance · MIT", "crates/rustyedge-ultra/weights/LICENSE-GigaEdge.txt"),
    notice!("OpenMoji · CC BY-SA 4.0", "crates/app/assets/openmoji/README.md"),
    notice!("Atkinson Hyperlegible Next · OFL", "crates/app/assets/fonts/atkinsonhyperlegiblenext-OFL.txt"),
    notice!("Inter · OFL", "crates/app/assets/fonts/inter-OFL.txt"),
    notice!("Source Sans 3 · OFL", "crates/app/assets/fonts/sourcesans3-OFL.txt"),
    #[cfg(feature = "native")]
    notice!("Mozilla Public License 2.0", "licenses/supplemental/MPL-2.0.txt"),
    ("Rust dependencies and source downloads", include_str!(concat!(env!("OUT_DIR"), "/rust.txt"))),
    #[cfg(feature = "native")]
    notice!("Blitz · MIT", "licenses/native/blitz-MIT.txt"),
    #[cfg(not(target_arch = "wasm32"))]
    notice!("LiveKit bindings · Apache 2.0", "vendor/libwebrtc/LICENSE"),
    #[cfg(not(target_arch = "wasm32"))]
    notice!("LiveKit patches, bindings and Implib.so", "vendor/webrtc-sys/NOTICE.md"),
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    notice!("WebRTC and codecs · Linux ARM64", "licenses/native/webrtc/linux-arm64-release-LICENSE.md"),
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    notice!("WebRTC and codecs · Linux x64", "licenses/native/webrtc/linux-x64-release-LICENSE.md"),
    #[cfg(all(windows, target_arch = "x86_64"))]
    notice!("WebRTC and codecs · Windows x64", "licenses/native/webrtc/win-x64-release-LICENSE.md"),
    #[cfg(not(target_arch = "wasm32"))]
    notice!("FFmpeg in WebRTC · LGPL 2.1", "licenses/LGPL-2.1.txt"),
    #[cfg(all(windows, feature = "nvenc"))]
    notice!("FFmpeg DLLs · LGPL 3", "licenses/LGPL-3.0.txt"),
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    notice!("FFmpeg, x264, x265 and ZVBI · v0.2.5 ARM64", "licenses/native/linux-media-v0.2.5.txt"),
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    notice!("AppImage runtime · MIT and dependencies", "licenses/native/appimage-runtime.txt"),
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    notice!("Linux media libraries · GPL 2", "licenses/GPL-2.0.txt"),
    #[cfg(accordance_nvcodec)]
    notice!("NVIDIA · API headers and SDK samples", "licenses/native/nvidia.txt"),
];

fn pages(mut text: &str) -> Vec<&str> {
    let mut result = Vec::new();
    while text.len() > 8192 {
        let end = text.floor_char_boundary(8192);
        let split = text[..end].rfind('\n').map_or(end, |i| i + 1);
        result.push(&text[..split]);
        text = &text[split..];
    }
    result.push(text);
    result
}

#[component]
pub(super) fn Notices() -> Element {
    let mediasoup_credit = include_str!("../../../../licenses/mediasoup.txt")
        .lines()
        .find(|line| line.starts_with("Copyright"))
        .unwrap_or_default();
    let mut selection = use_signal(|| 0usize);
    let mut page = use_signal(|| 0usize);
    let mut search = use_signal(String::new);
    let mut no_match = use_signal(|| false);
    let sections = use_memo(move || pages(NOTICES[selection()].1));
    let count = sections.read().len();
    let current = page().min(count - 1);
    let text = sections.read()[current];

    rsx! {
        section { class: "settings-card",
            h3 { class: "card-title", "Licenses and credits" }
            p { class: "secondary",
                "Accordance © 2026 Zazen9. You may redistribute and modify it under the GNU General Public License, version 3 only. There is no warranty. Select Accordance below for the full license. Third-party components retain their own terms."
            }
            p { class: "secondary", "mediasoup server · ISC License. {mediasoup_credit}" }
            if cfg!(accordance_nvcodec) {
                p { class: "secondary",
                    "This software contains source code provided by NVIDIA Corporation. © 2010–2022 (API headers) and © 2017–2022 (SDK samples). All rights reserved for the samples."
                }
            }
            p { class: "secondary",
                "Steam and the Steam logo are trademarks of Valve Corporation."
            }
            if !cfg!(target_arch = "wasm32") {
                p { class: "secondary",
                    "WebRTC includes FFmpeg © the FFmpeg developers, licensed under LGPL 2.1 or later."
                }
            }
            if cfg!(all(windows, feature = "nvenc")) {
                p { class: "secondary",
                    "Screen sharing uses separate FFmpeg DLLs under LGPL 3 or later. See FFmpeg-LICENSE.txt and Accordance-LICENSE.txt in the app folder."
                }
            }
            if cfg!(all(target_os = "linux", feature = "vaapi")) {
                p { class: "secondary",
                    "Screen sharing also uses system or bundled FFmpeg libraries. The v0.2.5 AppImages include GPL 2 or later FFmpeg with x264 and x265."
                }
            }
            if cfg!(feature = "native") {
                p { class: "secondary",
                    "Blitz includes Mozilla’s Bullet font by Mats Palmgren and an MPL 2.0 stylesheet. Source available under MPL 2.0 in vendor/blitz-dom/assets at github.com/Zazen9/Accordance for this version."
                }
            }
            SettingPicker {
                label: "License or component",
                choices: NOTICES.iter().enumerate().map(|(i, (name, _))| (i.to_string(), name.to_string())).collect(),
                current: selection().to_string(),
                on_change: move |value: String| {
                    if let Ok(i) = value.parse::<usize>() && i < NOTICES.len() {
                        search.set(String::new());
                        no_match.set(false);
                        page.set(0);
                        selection.set(i);
                    }
                },
            }
            if count > 1 {
                label { class: "field",
                    "Find in this notice"
                    input {
                        value: "{search}",
                        placeholder: "Component or notice number",
                        oninput: move |event| {
                            no_match.set(false);
                            search.set(event.value());
                        },
                    }
                }
                button {
                    class: "quiet",
                    disabled: search.read().trim().is_empty(),
                    onclick: move |_| {
                        let needle = search.read().trim().to_lowercase();
                        let found = (1..=count).map(|step| (current + step) % count)
                            .find(|&i| sections.read()[i].to_lowercase().contains(&needle));
                        no_match.set(found.is_none());
                        if let Some(i) = found {
                            page.set(i);
                        }
                    },
                    "Find next page"
                }
                if no_match() { span { class: "secondary", "No matching page" } }
                div { class: "list-row",
                    button { class: "quiet", disabled: current == 0, onclick: move |_| page.set(current.saturating_sub(1)), "Previous" }
                    span { class: "secondary", "Page {current + 1} of {count}" }
                    button { class: "quiet", disabled: current + 1 == count, onclick: move |_| page.set((current + 1).min(count - 1)), "Next" }
                }
            }
            p { class: "secondary card-body", style: "white-space: pre-wrap; overflow-wrap: anywhere;", "{text}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_pages_preserve_complete_text() {
        for &(title, body) in NOTICES {
            let chunks = pages(body);
            assert!(
                chunks.iter().all(|s| !s.is_empty() && s.len() <= 8192),
                "{title}"
            );
            assert_eq!(chunks.concat(), body, "{title}");
        }
        assert_eq!(pages(&"©".repeat(9000)).concat(), "©".repeat(9000));
    }
}
