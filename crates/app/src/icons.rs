//! Line icons for the Archsage Sapphire design (`docs/design`): 24 px strokes in the
//! current text colour, hidden from assistive technology since every control that uses
//! one also has a text label or an `aria-label`.

use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Mic,
    MicOff,
    Headphones,
    HeadphonesOff,
    PhoneOff,
    Camera,
    Monitor,
    StackedShares,
    Activity,
    Music,
    Sliders,
    Speaker,
    SpeakerOff,
    Hash,
    Voice,
    Paperclip,
    Eye,
    Picture,
    Play,
    Download,
    Chat,
    Bell,
    BellOff,
    Close,
    Check,
    Palette,
    SignOut,
    Gear,
    Overview,
    Link,
    Plus,
    Trash,
    Pencil,
    Save,
    Copy,
    Crown,
    Shield,
    Users,
    Menu,
    ChevronRight,
    ChevronLeft,
    ChevronUp,
    ChevronDown,
    Gavel,
    Smile,
    Database,
    // only the Blitz build's screen share uses these two
    #[allow(dead_code)]
    Expand,
    #[allow(dead_code)]
    Shrink,
}

impl Icon {
    /// stroke paths on a 24 × 24 grid
    fn paths(self) -> &'static [&'static str] {
        match self {
            Icon::Mic => &[
                "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3z",
                "M19 11a7 7 0 0 1-14 0",
                "M12 18v3",
            ],
            Icon::MicOff => &[
                "M3 3l18 18",
                "M9 9v3a3 3 0 0 0 5.1 2.1",
                "M15 9.3V6a3 3 0 0 0-5.7-1.3",
                "M17 16.9A7 7 0 0 1 5 11",
                "M19 11a7 7 0 0 1-.4 2.3",
                "M12 18v3",
            ],
            Icon::Headphones => &[
                "M3 18v-6a9 9 0 0 1 18 0v6",
                "M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3z",
                "M3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z",
            ],
            Icon::HeadphonesOff => &[
                "M3 3l18 18",
                "M3 18v-6a9 9 0 0 1 2.6-6.4",
                "M8.6 3.7A9 9 0 0 1 21 12v4",
                "M3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z",
            ],
            Icon::PhoneOff => {
                &["M3 14.5c5-4.7 13-4.7 18 0l-2 2.5-3.5-1.2v-2.4c-2.3-.8-4.7-.8-7 0v2.4L5 17z"]
            }
            Icon::Camera => &["M3 7h12v10H3z", "M15 10.5l6-3.5v10l-6-3.5"],
            Icon::Monitor => &["M3 4h18v12H3z", "M8 20h8", "M12 16v4"],
            Icon::StackedShares => &[
                "M9 3h12v7H9z",
                "M9 14h12v7H9z",
                "M3 6h2",
                "M3 12h2",
                "M3 18h2",
            ],
            Icon::Activity => &["M3 12h4l3-7 4 14 3-7h4"],
            Icon::Music => &[
                "M9 17V5l11-2v12",
                "M9 17a3 2 0 1 1-6 0 3 2 0 0 1 6 0z",
                "M20 15a3 2 0 1 1-6 0 3 2 0 0 1 6 0z",
            ],
            Icon::Sliders => &[
                "M4 7h10",
                "M18 7h2",
                "M16 5v4",
                "M4 17h2",
                "M10 17h10",
                "M8 15v4",
            ],
            Icon::Speaker => &[
                "M4 9h4l5-4v14l-5-4H4z",
                "M16 9a4 4 0 0 1 0 6",
                "M18.5 6.5a8 8 0 0 1 0 11",
            ],
            Icon::SpeakerOff => &["M4 9h4l5-4v14l-5-4H4z", "M17 9l5 6", "M22 9l-5 6"],
            Icon::Hash => &["M5 9h15", "M4 15h15", "M10 3 8 21", "M16 3l-2 18"],
            Icon::Voice => &["M4 10v4", "M8 7v10", "M12 4v16", "M16 7v10", "M20 10v4"],
            Icon::Paperclip => &[
                "M21 11.5 12.5 20a5 5 0 0 1-7-7L14 4.5a3.4 3.4 0 0 1 4.8 4.8l-8.5 8.5a1.7 1.7 0 0 1-2.4-2.4L15.5 7.8",
            ],
            Icon::Chat => &["M4 5h16v11H9l-5 4z"],
            Icon::Bell => &[
                "M18 8a6 6 0 0 0-12 0c0 7-3 7-3 9h18c0-2-3-2-3-9",
                "M10 21h4",
            ],
            Icon::BellOff => &[
                "M3 3l18 18",
                "M10 21h4",
                "M6 8c0 7-3 7-3 9h14",
                "M9 3a6 6 0 0 1 9 5v4",
            ],
            Icon::Close => &["M6 6l12 12", "M18 6 6 18"],
            Icon::Check => &["M5 12.5l4.5 4.5L19 7"],
            Icon::Palette => &[
                "M12 3a9 9 0 1 0 0 18c1.2 0 2-.8 2-1.8 0-.5-.2-.9-.5-1.2-.3-.3-.5-.7-.5-1.2 0-1 .8-1.8 1.8-1.8H17a4 4 0 0 0 4-4c0-4.4-4-8-9-8z",
                "M7.5 11.5h.01",
                "M10 7.5h.01",
                "M14.5 7.5h.01",
            ],
            Icon::Gear => &[
                "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
                "M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z",
            ],
            Icon::Link => &[
                "M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7",
                "M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7",
            ],
            Icon::Expand => &["M9 4H4v5", "M15 4h5v5", "M20 15v5h-5", "M4 15v5h5"],
            Icon::Shrink => &["M4 9h5V4", "M20 9h-5V4", "M15 20v-5h5", "M9 20v-5H4"],
            Icon::Plus => &["M12 5v14", "M5 12h14"],
            Icon::Eye => &[
                "M2 12s3.6-6 10-6 10 6 10 6-3.6 6-10 6S2 12 2 12Z",
                "M15 12a3 3 0 1 1-6 0 3 3 0 0 1 6 0Z",
            ],
            Icon::Picture => &["M3 5h18v14H3z", "m3 15 5-5 4 4 3-3 6 6", "M16 8h.01"],
            Icon::Play => &["M9 5v14l11-7z"],
            Icon::Download => &["M12 3v12m-4-4 4 4 4-4", "M4 16v4h16v-4"],
            Icon::Trash => &[
                "M4 7h16",
                "M10 11v6",
                "M14 11v6",
                "M6 7l1 13h10l1-13",
                "M9 7V4h6v3",
            ],
            Icon::Pencil => &["m4 16-1 5 5-1L20 8l-4-4L4 16z", "m14 6 4 4"],
            Icon::Save => &["M4 3h13l4 4v14H3V3h1z", "M7 3v6h9V3", "M7 21v-8h10v8"],
            Icon::Copy => &["M9 9h11v11H9z", "M5 15H4V4h11v1"],
            Icon::Crown => &["M3 8l4 4 5-7 5 7 4-4-2 11H5z"],
            Icon::Shield => &["M12 3l7 3v5c0 4.5-3 8.3-7 10-4-1.7-7-5.5-7-10V6z"],
            Icon::Menu => &["M3 6h18M3 12h18M3 18h18"],
            Icon::Users => &[
                "M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8z",
                "M2 21v-1a6 6 0 0 1 12 0v1",
                "M16 3.1a4 4 0 0 1 0 7.8",
                "M22 21v-1a6 6 0 0 0-4-5.7",
            ],
            Icon::ChevronRight => &["M9 6l6 6-6 6"],
            Icon::ChevronLeft => &["M15 6l-6 6 6 6"],
            Icon::ChevronUp => &["M6 15l6-6 6 6"],
            Icon::ChevronDown => &["M6 9l6 6 6-6"],
            Icon::Gavel => &[
                "M14 13l-7.5 7.5a2.1 2.1 0 0 1-3-3L11 10",
                "M16 16l6-6",
                "M8 8l6-6",
                "M9 7l8 8",
                "M21 11l-8-8",
            ],
            Icon::Smile => &[
                "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18z",
                "M8 14s1.5 2 4 2 4-2 4-2",
                "M9 9h.01",
                "M15 9h.01",
            ],
            Icon::Database => &[
                "M12 8c4.4 0 8-1.3 8-3s-3.6-3-8-3-8 1.3-8 3 3.6 3 8 3z",
                "M4 5v14c0 1.7 3.6 3 8 3s8-1.3 8-3V5",
                "M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3",
            ],
            Icon::Overview => &[
                "M4 4h7v7H4z",
                "M13 4h7v7h-7z",
                "M4 13h7v7H4z",
                "M13 13h7v7h-7z",
            ],
            Icon::SignOut => &[
                "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4",
                "M16 17l5-5-5-5",
                "M21 12H9",
            ],
        }
    }
}

#[component]
pub fn Svg(icon: Icon, #[props(default = 18)] size: u32) -> Element {
    rsx! {
        svg {
            class: "icon",
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            for path in icon.paths() {
                path { d: "{path}" }
            }
        }
    }
}

/// the default emblem, "chord" (concept 4 of the emblem study): three rings meeting in
/// one point, voices in accord. It takes the theme's `--accent` and `--brand-gold`, so it
/// sits in any palette. Servers show their own logo instead when they have one
/// (`brand::ServerEmblem`)
#[component]
pub fn BrandMark(#[props(default = 32)] size: u32) -> Element {
    // the rings take `currentColor` (the accent, from CSS) and the centre point is a
    // positioned circle in `--brand-gold`: Blitz, the desktop renderer, does not resolve
    // `var()` inside SVG, but it does resolve `currentColor`
    rsx! {
        span {
            class: "brand-mark",
            style: "width: {size}px; height: {size}px",
            "aria-hidden": "true",
            svg {
                width: "{size}",
                height: "{size}",
                view_box: "0 0 64 64",
                g { fill: "none", stroke: "currentColor", stroke_width: "3.4",
                    circle { cx: "32", cy: "22", r: "12" }
                    circle { cx: "23", cy: "38", r: "12" }
                    circle { cx: "41", cy: "38", r: "12" }
                }
            }
            span { class: "brand-mark-point" }
        }
    }
}
