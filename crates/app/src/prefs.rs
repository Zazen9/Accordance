//! Local preferences that are not secret: the chosen microphone and speakers, the
//! screen share settings and the theme. Desktop
//! keeps them in `<config dir>/accordance-rs/preferences.json`, the web in
//! `localStorage`. Credentials never go here. A missing or unreadable store gives the
//! defaults, and a failed save only logs, so preferences can never stop the app.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    /// an `AudioDevice::id`; `None` is the system default
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub microphone: voice_engine::MicrophoneSettings,
    pub screen: ScreenShareSettings,
    pub theme: Theme,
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
    /// Ink or Parchment, following the system's light or dark preference
    System,
}

impl Theme {
    pub const ALL: [Theme; 9] = [
        Theme::Sapphire,
        Theme::Ink,
        Theme::Parchment,
        Theme::Pearl,
        Theme::RoseOpal,
        Theme::Abalone,
        Theme::BlackPearl,
        Theme::Dusk,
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
            Theme::System => "system",
        }
    }
}

/// what a screen share asks for; the defaults are the React client's (1080p, 30 fps,
/// `DEFAULT_BITRATE` 6000 kb/s)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenShareSettings {
    /// 720, 1080 or 1440 lines, 16:9
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    /// share the computer's sound too
    pub audio: bool,
}

impl Default for ScreenShareSettings {
    fn default() -> Self {
        Self {
            height: 1080,
            fps: 30,
            bitrate_kbps: 6000,
            audio: false,
        }
    }
}

impl ScreenShareSettings {
    pub const HEIGHTS: [u32; 3] = [720, 1080, 1440];
    pub const FRAME_RATES: [u32; 2] = [30, 60];
    pub const BITRATES_KBPS: [u32; 4] = [2500, 6000, 10000, 16000];

    /// the 16:9 width for the chosen height
    pub fn width(&self) -> u32 {
        self.height * 16 / 9
    }
}

impl Preferences {
    fn from_json(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn load() -> Self {
        store::read()
            .map(|text| Self::from_json(&text))
            .unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_saved_and_partial_and_broken_preferences() {
        let saved = Preferences {
            input_device: Some("USB Mic".into()),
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
