//! Local preferences that are not secret: the chosen microphone and speakers, the
//! screen share settings and the theme. Desktop
//! keeps them in `<config dir>/accordance-rs/preferences.json`, the web in
//! `localStorage`. Credentials never go here. A missing or unreadable store gives the
//! defaults, and a failed save only logs, so preferences can never stop the app.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    /// an `AudioDevice::id`; `None` is the system default
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub push_to_talk: crate::push_to_talk::Binding,
    pub microphone: voice_engine::MicrophoneSettings,
    /// which one-time microphone default changes this store has had; see
    /// [`Preferences::upgrade`]. A store saved before it existed reads as 0
    #[serde(default = "MicrophoneRevision::unrecorded")]
    pub microphone_revision: MicrophoneRevision,
    #[serde(alias = "playbackDynamics")]
    pub microphone_dynamics: voice_engine::MicrophoneDynamics,
    pub screen: ScreenShareSettings,
    pub stacked_shares: bool,
    pub sidebar_width: Option<u32>,
    pub theme: Theme,
    pub chat_font: ChatFont,
    pub chat_text_size: ChatTextSize,
    pub updates: UpdatePreferences,
    #[cfg(any(target_os = "linux", windows))]
    pub startup_initialized: bool,
    pub notifications: crate::notifications::NotificationPreferences,
    /// members' voice volumes in percent (100 unchanged; absent is 100), by
    /// `notifications::scope` (server and own account) and member user id
    pub member_volumes: BTreeMap<String, BTreeMap<i64, u16>>,
}

/// A new store starts at the current revision; a field missing from an older store
/// reads as 0 (the field's own `serde(default)`, not [`Preferences::default`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MicrophoneRevision(u8);

impl MicrophoneRevision {
    const CURRENT: Self = Self(1);

    fn unrecorded() -> Self {
        Self(0)
    }
}

impl Default for MicrophoneRevision {
    fn default() -> Self {
        Self::CURRENT
    }
}

/// how the desktop app looks for new releases (`update.rs`)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdatePreferences {
    /// look at launch and every few hours
    pub check_automatically: bool,
    /// offer pre-releases too; every release so far is one
    pub include_prereleases: bool,
    /// a version the user chose to skip; its notice stays hidden
    pub skipped_version: Option<String>,
}

impl Default for UpdatePreferences {
    fn default() -> Self {
        Self {
            check_automatically: true,
            include_prereleases: true,
            skipped_version: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatFont {
    #[default]
    System,
    Inter,
    AtkinsonHyperlegibleNext,
    SourceSans3,
}

impl ChatFont {
    pub const ALL: [Self; 4] = [
        Self::System,
        Self::Inter,
        Self::AtkinsonHyperlegibleNext,
        Self::SourceSans3,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System default",
            Self::Inter => "Inter",
            Self::AtkinsonHyperlegibleNext => "Atkinson Hyperlegible Next",
            Self::SourceSans3 => "Source Sans 3",
        }
    }

    fn css(self) -> &'static str {
        match self {
            Self::System => "system-ui, sans-serif",
            Self::Inter => "Inter, system-ui, sans-serif",
            Self::AtkinsonHyperlegibleNext => "'Atkinson Hyperlegible Next', system-ui, sans-serif",
            Self::SourceSans3 => "'Source Sans 3', system-ui, sans-serif",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatTextSize {
    Small,
    #[default]
    Default,
    Large,
    ExtraLarge,
}

impl ChatTextSize {
    pub const ALL: [Self; 4] = [Self::Small, Self::Default, Self::Large, Self::ExtraLarge];

    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Default => "Default",
            Self::Large => "Large",
            Self::ExtraLarge => "Extra large",
        }
    }

    fn css(self) -> &'static str {
        match self {
            Self::Small => "0.933rem",
            Self::Default => "1rem",
            Self::Large => "1.133rem",
            Self::ExtraLarge => "1.267rem",
        }
    }
}

/// the appearance choices from `docs/design/archsage-sapphire.png`, and the gradient themes
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Sapphire,
    Ink,
    Parchment,
    Pearl,
    #[serde(rename = "opal")]
    RoseOpal,
    Abalone,
    BlackPearl,
    Dusk,
    BlueHour,
    NeonArcade,
    CottonCandy,
    /// Ink or Parchment, following the system's light or dark preference
    System,
}

impl Theme {
    pub const ALL: [Theme; 12] = [
        Theme::Sapphire,
        Theme::Ink,
        Theme::Parchment,
        Theme::Pearl,
        Theme::RoseOpal,
        Theme::Abalone,
        Theme::BlackPearl,
        Theme::Dusk,
        Theme::BlueHour,
        Theme::NeonArcade,
        Theme::CottonCandy,
        Theme::System,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Theme::Sapphire => "Archsage Sapphire",
            Theme::Ink => "Ink",
            Theme::Parchment => "Parchment",
            Theme::Pearl => "Pearl",
            Theme::RoseOpal => "Rose Opal",
            Theme::Abalone => "Abalone",
            Theme::BlackPearl => "Black Pearl",
            Theme::Dusk => "Dusk",
            Theme::BlueHour => "Blue Hour",
            Theme::NeonArcade => "Neon Arcade",
            Theme::CottonCandy => "Cotton Candy",
            Theme::System => "System",
        }
    }

    /// the `data-theme` value, which selects the stylesheet's tokens
    pub fn attribute(self) -> &'static str {
        match self {
            Theme::Sapphire => "sapphire",
            Theme::Ink => "ink",
            Theme::Parchment => "parchment",
            Theme::Pearl => "pearl",
            Theme::RoseOpal => "opal",
            Theme::Abalone => "abalone",
            Theme::BlackPearl => "blackpearl",
            Theme::Dusk => "dusk",
            Theme::BlueHour => "bluehour",
            Theme::NeonArcade => "neonarcade",
            Theme::CottonCandy => "cottoncandy",
            Theme::System => "system",
        }
    }

    /// the theme's `--accent` from `assets/main.css`, for drawing that cannot use CSS (the
    /// frame around a screen share); System follows the window's light or dark theme
    #[cfg(any(
        test,
        all(
            feature = "native",
            not(feature = "desktop"),
            not(target_arch = "wasm32")
        )
    ))]
    pub fn accent(self, system_dark: bool) -> [u8; 3] {
        match self {
            Theme::Sapphire => [0xa5, 0xbb, 0xff],
            Theme::Ink => [0xcc, 0xd9, 0xf8],
            Theme::System if system_dark => [0xcc, 0xd9, 0xf8],
            Theme::Parchment | Theme::System => [0x2e, 0x51, 0x8b],
            Theme::Pearl => [0x57, 0x47, 0x8f],
            Theme::RoseOpal => [0x8a, 0x2f, 0x63],
            Theme::Abalone => [0x8f, 0xe0, 0xd2],
            Theme::BlackPearl => [0xd5, 0xcc, 0xf2],
            Theme::Dusk => [0xff, 0xb9, 0xa3],
            Theme::BlueHour => [0xb4, 0xc9, 0xff],
            Theme::NeonArcade => [0x83, 0xe5, 0xff],
            Theme::CottonCandy => [0x39, 0x4c, 0x91],
        }
    }
}

/// Screen share settings, defaulting to 1080p30 and automatic bitrate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenShareSettings {
    /// 720, 1080 or 1440 lines, 16:9
    pub height: u32,
    pub fps: u32,
    pub automatic_bitrate: bool,
    /// The last manual bitrate, kept when switching back to Auto.
    pub bitrate_kbps: u32,
    /// share the computer's sound too
    pub audio: bool,
}

impl Default for ScreenShareSettings {
    fn default() -> Self {
        Self {
            height: 1080,
            fps: 30,
            automatic_bitrate: true,
            bitrate_kbps: 6000,
            audio: false,
        }
    }
}

impl ScreenShareSettings {
    pub const HEIGHTS: [u32; 3] = [720, 1080, 1440];
    pub const FRAME_RATES: [u32; 2] = [30, 60];
    pub const BITRATES_KBPS: [u32; 4] = [2500, 6000, 10000, 16000];

    pub fn automatic_bitrate_kbps(&self) -> u32 {
        // The resolutions are all 16:9, so pixel throughput scales with height² × fps.
        // Keep the established 6 Mb/s ceiling at 1080p30 and round to 0.5 Mb/s.
        let height_scale = f64::from(self.height) / 1080.0;
        let rate = 6000.0 * height_scale.powi(2) * (f64::from(self.fps) / 30.0);
        ((rate / 500.0).round() * 500.0).clamp(2500.0, 16000.0) as u32
    }

    pub fn effective_bitrate_kbps(&self) -> u32 {
        if self.automatic_bitrate {
            self.automatic_bitrate_kbps()
        } else {
            self.bitrate_kbps
        }
    }

    /// the 16:9 width for the chosen height
    pub fn width(&self) -> u32 {
        self.height * 16 / 9
    }
}

impl Preferences {
    /// a member's voice volume in percent, within what this platform plays
    pub fn member_volume(&self, scope: &str, user_id: i64) -> u16 {
        let percent = self
            .member_volumes
            .get(scope)
            .and_then(|volumes| volumes.get(&user_id))
            .copied()
            .unwrap_or(100);
        percent.min(max_member_volume())
    }

    /// keeps a member's voice volume; 100 forgets it
    pub fn set_member_volume(&mut self, scope: &str, user_id: i64, percent: u16) {
        let percent = percent.min(max_member_volume());

        if percent == 100 {
            if let Some(volumes) = self.member_volumes.get_mut(scope) {
                volumes.remove(&user_id);
                if volumes.is_empty() {
                    self.member_volumes.remove(scope);
                }
            }
        } else {
            self.member_volumes
                .entry(scope.to_owned())
                .or_default()
                .insert(user_id, percent);
        }
    }

    /// the volumes for joining voice, as the engine's gains
    pub fn member_gains(&self, scope: &str) -> HashMap<i64, f32> {
        self.member_volumes
            .get(scope)
            .into_iter()
            .flatten()
            .map(|(&user_id, &percent)| {
                (user_id, f32::from(percent.min(max_member_volume())) / 100.0)
            })
            .collect()
    }

    pub fn chat_style(&self) -> String {
        format!(
            "--chat-font: {}; --chat-size: {};",
            self.chat_font.css(),
            self.chat_text_size.css(),
        )
    }

    fn from_json(text: &str) -> Self {
        serde_json::from_str::<Self>(text)
            .unwrap_or_default()
            .upgrade()
    }

    pub fn load() -> Self {
        store::read()
            .map(|text| Self::from_json(&text))
            .unwrap_or_default()
    }

    /// Applies new defaults once to stores saved before them. Revision 1 turned the
    /// speech-aware gate on (2026-12-13); a member who turns it off afterwards keeps
    /// it off, since the revision is saved with the choice.
    fn upgrade(mut self) -> Self {
        if self.microphone_revision.0 < 1 {
            self.microphone.speech_gate = true;
        }
        self.microphone_revision = MicrophoneRevision::CURRENT;
        self
    }

    pub fn save(&self) {
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };

        if let Err(error) = store::write(&text) {
            eprintln!("preferences not saved: {error}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod store {
    use std::{fs, io, path::PathBuf};

    fn path() -> Option<PathBuf> {
        Some(
            dirs::config_dir()?
                .join("accordance-rs")
                .join("preferences.json"),
        )
    }

    pub fn read() -> Option<String> {
        fs::read_to_string(path()?).ok()
    }

    /// a few hundred bytes on a user's choice, so written in place on the UI thread;
    /// through a temporary file so a crash mid-write cannot leave half a file
    pub fn write(text: &str) -> io::Result<()> {
        let path = path().ok_or_else(|| io::Error::other("no config directory"))?;

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let temporary = path.with_extension("json.tmp");

        fs::write(&temporary, text)?;
        fs::rename(&temporary, &path)
    }
}

#[cfg(target_arch = "wasm32")]
mod store {
    const KEY: &str = "accordance-rs.preferences";

    // storage access throws in private windows and with site data blocked
    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok().flatten()
    }

    pub fn read() -> Option<String> {
        storage()?.get_item(KEY).ok().flatten()
    }

    pub fn write(text: &str) -> Result<(), String> {
        storage()
            .ok_or_else(|| "no local storage".to_string())?
            .set_item(KEY, text)
            .map_err(|error| format!("{error:?}"))
    }
}

/// the loudest member volume this platform plays, in percent
pub fn max_member_volume() -> u16 {
    (voice_engine::MAX_MEMBER_VOLUME * 100.0).round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speech_gate_is_on_by_default_and_turned_on_once_for_older_stores() {
        assert!(Preferences::default().microphone.speech_gate);
        let older = Preferences::from_json(r#"{"microphone":{"speechGate":false}}"#);
        assert!(older.microphone.speech_gate);
        let mut chosen = older;
        chosen.microphone.speech_gate = false;
        let saved = serde_json::to_string(&chosen).unwrap();
        assert!(!Preferences::from_json(&saved).microphone.speech_gate);
    }

    #[test]
    fn share_bitrate_defaults_to_auto_and_preserves_the_manual_value() {
        for (height, fps, expected) in [
            (720, 30, 2500),
            (720, 60, 5500),
            (1080, 30, 6000),
            (1080, 60, 12000),
            (1440, 30, 10500),
            (1440, 60, 16000),
        ] {
            let settings = ScreenShareSettings {
                height,
                fps,
                ..Default::default()
            };
            assert_eq!(settings.effective_bitrate_kbps(), expected);
        }
        let mut settings = Preferences::from_json(r#"{"screen":{"bitrateKbps":10000}}"#).screen;
        assert_eq!(settings.effective_bitrate_kbps(), 6000);
        settings.automatic_bitrate = false;
        assert_eq!(settings.effective_bitrate_kbps(), 10000);
    }

    /// the `--accent` of the `nth` rule whose selector list contains `selector`
    fn css_accent(selector: &str, nth: usize) -> [u8; 3] {
        let css = include_str!("../assets/main.css");
        let at = css
            .match_indices(selector)
            .nth(nth)
            .unwrap_or_else(|| panic!("no rule {nth} for {selector}"))
            .0;
        let rule = &css[at..];
        let body = &rule[..rule.find('}').unwrap()];
        let value = body.split("--accent:").nth(1).unwrap().trim_start();
        let hex = &value[1..7];

        [0, 2, 4].map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
    }

    #[test]
    fn accents_match_the_stylesheet() {
        for theme in Theme::ALL {
            let selector = match theme {
                Theme::Sapphire => ":root {".to_owned(),
                other => format!("[data-theme=\"{}\"]", other.attribute()),
            };

            // System's first rule is the dark one (shared with Ink); its second, the light
            assert_eq!(theme.accent(true), css_accent(&selector, 0), "{theme:?}");
            if theme == Theme::System {
                assert_eq!(
                    theme.accent(false),
                    css_accent(&selector, 1),
                    "light system"
                );
            } else {
                assert_eq!(theme.accent(false), theme.accent(true), "{theme:?}");
            }
        }
    }

    #[test]
    fn member_volumes_are_kept_per_server_and_100_is_forgotten() {
        let mut preferences = Preferences::default();
        let max = max_member_volume();

        preferences.set_member_volume("a/1", 7, 50);
        preferences.set_member_volume("a/1", 8, 1000);
        assert_eq!(preferences.member_volume("a/1", 7), 50);
        assert_eq!(preferences.member_volume("a/1", 8), max);
        assert_eq!(preferences.member_volume("b/1", 7), 100);
        assert_eq!(preferences.member_gains("a/1").get(&7), Some(&0.5));

        preferences.set_member_volume("a/1", 7, 100);
        preferences.set_member_volume("a/1", 8, 100);
        assert!(preferences.member_volumes.is_empty());

        // saved volumes read back through JSON, whose map keys are strings
        preferences.set_member_volume("a/1", 7, 0);
        let text = serde_json::to_string(&preferences).unwrap();
        let read: Preferences = serde_json::from_str(&text).unwrap();
        assert_eq!(read.member_volume("a/1", 7), 0);
    }

    #[test]
    fn reads_saved_and_partial_and_broken_preferences() {
        let saved = Preferences {
            input_device: Some("USB Mic".into()),
            push_to_talk: crate::push_to_talk::Binding::F9,
            sidebar_width: Some(280),
            chat_font: ChatFont::AtkinsonHyperlegibleNext,
            chat_text_size: ChatTextSize::Large,
            ..Preferences::default()
        };
        let text = serde_json::to_string(&saved).unwrap();

        assert_eq!(Preferences::from_json(&text), saved);
        assert_eq!(
            Preferences::from_json(r#"{"outputDevice":"index:1","later":true}"#).output_device,
            Some("index:1".into())
        );
        assert_eq!(Preferences::from_json("not json"), Preferences::default());
        assert_eq!(
            Preferences::from_json(r#"{"screen":{"fps":60}}"#).screen,
            ScreenShareSettings {
                fps: 60,
                ..ScreenShareSettings::default()
            }
        );
        assert_eq!(ScreenShareSettings::default().width(), 1920);
        assert_eq!(
            Preferences::from_json(r#"{"theme":"parchment"}"#).theme,
            Theme::Parchment
        );
        // each theme is saved under the name the stylesheet uses
        for theme in Theme::ALL {
            assert_eq!(
                serde_json::to_value(theme).unwrap(),
                serde_json::json!(theme.attribute())
            );
        }
        // an unknown theme from a newer build falls back to every default
        assert_eq!(
            Preferences::from_json(r#"{"theme":"neon"}"#),
            Preferences::default()
        );
    }
}
