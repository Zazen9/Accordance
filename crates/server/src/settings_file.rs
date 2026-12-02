//! The admin-panel settings mirrored in `config.ini` (`[settings]` and `[storage]`), so
//! they can be changed in either place:
//!
//! - at start, every value the file sets is applied to the database; settings the file
//!   lacks are added to it with their current values and a short explanation;
//! - an admin-panel change rewrites just those lines, keeping comments and layout;
//! - an edit to the file while the server runs is picked up within a few seconds and
//!   published to connected clients.
//!
//! An empty value is left to the admin panel. The join password stays out of the file.
//! The database keeps its copy, so the TypeScript server reads the same values (it drops
//! the comments if it rewrites the file).

use crate::{publishers, state::AppState, trpc};
use serde_json::{Map, Value};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

/// how often the file is checked for edits
const WATCH_EVERY: Duration = Duration::from_secs(3);

/// (section, key, explanation), in the order they are written
const ENTRIES: &[(&str, &str, &str)] = &[
    (
        "settings",
        "name",
        "Server name shown to members (2 to 24 characters).",
    ),
    (
        "settings",
        "description",
        "Short description shown to members (up to 128 characters).",
    ),
    (
        "settings",
        "allowNewUsers",
        "Let anyone register; when false, new accounts need an invite.",
    ),
    (
        "settings",
        "onlyAskForPasswordOnFirstJoin",
        "Ask for the join password only on a member's first join.",
    ),
    (
        "settings",
        "directMessagesEnabled",
        "Allow direct messages between members.",
    ),
    ("settings", "enableSearch", "Allow message search."),
    (
        "settings",
        "enableLinkPreviews",
        "Show previews for links in messages.",
    ),
    (
        "settings",
        "webRtcSimulcastEnabled",
        "Send several video qualities so each viewer gets one that fits.",
    ),
    (
        "settings",
        "showWelcomeDialog",
        "Show the welcome dialog on a member's first join.",
    ),
    ("settings", "enablePlugins", "Run server plugins."),
    ("settings", "metricsEnabled", "Collect server metrics."),
    ("storage", "storageUploadEnabled", "Allow file uploads."),
    (
        "storage",
        "storageFileSharingInDirectMessages",
        "Allow files in direct messages.",
    ),
    (
        "storage",
        "storageQuota",
        "Total upload space for the server, in bytes (0 for no limit).",
    ),
    (
        "storage",
        "storageUploadMaxFileSize",
        "Largest single upload, in bytes.",
    ),
    (
        "storage",
        "storageMaxAvatarSize",
        "Largest avatar, in bytes.",
    ),
    (
        "storage",
        "storageMaxBannerSize",
        "Largest profile banner, in bytes.",
    ),
    (
        "storage",
        "storageMaxFilesPerMessage",
        "Most files in one message (0 to 20).",
    ),
    (
        "storage",
        "storageSpaceQuotaByUser",
        "Upload space per member, in bytes (0 for no limit).",
    ),
    (
        "storage",
        "storageOverflowAction",
        "When the server quota is full: delete (oldest files go) or prevent (uploads refused).",
    ),
    (
        "storage",
        "storageSignedUrlsEnabled",
        "Give file links an expiring signature.",
    ),
    (
        "storage",
        "storageSignedUrlsTtlSeconds",
        "How long a signed file link works, in seconds.",
    ),
    (
        "storage",
        "storageSignedUrlsIncludeAssets",
        "Also sign avatars, banners, emojis and the logo.",
    ),
    (
        "storage",
        "storageImageOptimizationEnabled",
        "Recompress uploaded images.",
    ),
    (
        "storage",
        "storageImageOptimizationQuality",
        "Image recompression quality (1 to 100).",
    ),
    (
        "storage",
        "storageMediaProxyEnabled",
        "Fetch linked media through the server.",
    ),
    (
        "storage",
        "storageMediaProxyMaxSize",
        "Largest proxied media, in bytes (1 MiB to 2 GiB).",
    ),
    (
        "storage",
        "storageMediaProxyTimeoutSeconds",
        "Proxied media fetch timeout, in seconds (1 to 60).",
    ),
    (
        "storage",
        "storageMediaProxyCacheSeconds",
        "How long clients may cache proxied media, in seconds.",
    ),
    (
        "storage",
        "storageMediaProxyMaxRedirects",
        "Most redirects followed for proxied media (0 to 10).",
    ),
];

pub struct SettingsFile {
    path: PathBuf,
    /// the file's modification time as this server last read or wrote it
    seen: Mutex<Option<SystemTime>>,
}

impl SettingsFile {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            seen: Mutex::new(None),
        }
    }

    /// an admin-panel change: the changed settings' lines are rewritten
    pub fn write_back(&self, values: &Map<String, Value>) {
        let mut seen = self.seen.lock().unwrap();
        let mut text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let mut changed = false;

        for (section, key, _) in ENTRIES {
            if let Some(value) = values.get(*key) {
                text = set_line(&text, section, key, &format_value(value), None);
                changed = true;
            }
        }

        if changed {
            match std::fs::write(&self.path, &text) {
                Ok(()) => *seen = modified(&self.path),
                Err(error) => tracing::warn!("config.ini not updated: {error}"),
            }
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

/// applies the file at start, fills in missing settings, then watches for edits
pub async fn start(state: &AppState) -> Result<(), String> {
    let file = &state.settings_file;
    let settings = crate::settings::get(state)
        .await
        .map_err(|error| format!("server settings: {error}"))?;
    let mut text = std::fs::read_to_string(&file.path).unwrap_or_default();
    let ini = ini::Ini::load_from_str(&text).unwrap_or_default();
    let mut missing = false;

    for (section, key, comment) in ENTRIES {
        if ini.get_from(Some(*section), key).is_none() {
            let current = settings.get(*key).cloned().unwrap_or(Value::Null);
            text = set_line(&text, section, key, &format_value(&current), Some(comment));
            missing = true;
        }
    }

    if missing && let Err(error) = std::fs::write(&file.path, &text) {
        tracing::warn!("config.ini: settings not added: {error}");
    }

    apply(state, false).await;

    let state = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(WATCH_EVERY).await;
            let now = modified(&state.settings_file.path);
            let edited = {
                let seen = state.settings_file.seen.lock().unwrap();
                now.is_some() && now != *seen
            };
            if edited {
                apply(&state, true).await;
            }
        }
    });
    Ok(())
}

/// the file's values to the database; `publish` tells connected clients
async fn apply(state: &AppState, publish: bool) {
    let path = &state.settings_file.path;
    *state.settings_file.seen.lock().unwrap() = modified(path);

    let ini = match ini::Ini::load_from_file(path) {
        Ok(ini) => ini,
        Err(error) => {
            tracing::warn!("config.ini unreadable, settings not applied: {error}");
            return;
        }
    };
    let current = match crate::settings::get(state).await {
        Ok(settings) => settings,
        Err(error) => {
            tracing::error!("server settings: {error}");
            return;
        }
    };

    let mut values = Map::new();
    for (section, key, _) in ENTRIES {
        let Some(text) = ini.get_from(Some(*section), key) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        match trpc::parse_setting(key, text) {
            Ok(value) if current.get(*key) != Some(&value) => {
                values.insert((*key).to_owned(), value);
            }
            Ok(_) => {}
            Err(error) => tracing::warn!("config.ini [{section}] {error}; kept the current value"),
        }
    }

    if values.is_empty() {
        return;
    }

    let keys: Vec<_> = values.keys().cloned().collect();
    if let Err(error) = trpc::update_settings_row(state, &values).await {
        tracing::error!("config.ini settings not applied: {}", error.message);
        return;
    }
    tracing::info!("config.ini applied: {}", keys.join(", "));

    if publish && let Err(error) = publishers::publish_settings(state).await {
        tracing::error!("publishing settings: {error}");
    }
}

/// a value as `config.ini` holds it; text is quoted, with backslashes, quotes and line
/// breaks escaped, which both servers' ini readers undo
fn format_value(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => {
            let mut escaped = String::with_capacity(text.len() + 2);
            escaped.push('"');
            for c in text.chars() {
                match c {
                    '\\' => escaped.push_str("\\\\"),
                    '"' => escaped.push_str("\\\""),
                    '\n' => escaped.push_str("\\n"),
                    '\r' => escaped.push_str("\\r"),
                    '\t' => escaped.push_str("\\t"),
                    c => escaped.push(c),
                }
            }
            escaped.push('"');
            escaped
        }
        other => other.to_string(),
    }
}

/// `key=value` in `[section]`: the existing line is replaced in place, a new one goes at
/// the end of the section (after `; comment` when given), and a missing section is added
fn set_line(text: &str, section: &str, key: &str, value: &str, comment: Option<&str>) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let header = format!("[{section}]");
    let line = format!("{key}={value}");
    let is_key = |candidate: &str| {
        let candidate = candidate.trim_start();
        candidate
            .strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with('='))
    };

    let mut insert = Vec::new();
    if let Some(comment) = comment {
        insert.push(format!("; {comment}"));
    }
    insert.push(line.clone());

    match lines.iter().position(|l| l.trim() == header) {
        Some(start) => {
            let end = lines[start + 1..]
                .iter()
                .position(|l| l.trim_start().starts_with('['))
                .map_or(lines.len(), |offset| start + 1 + offset);

            if let Some(found) = (start + 1..end).find(|&i| is_key(&lines[i])) {
                lines[found] = line;
            } else {
                // before the blank lines that close the section
                let mut at = end;
                while at > start + 1 && lines[at - 1].trim().is_empty() {
                    at -= 1;
                }
                lines.splice(at..at, insert);
            }
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(header);
            lines.extend(insert);
        }
    }

    let mut text = lines.join("\n");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_in_place_and_keeps_comments() {
        let text = "; mine\n[server]\nport=4991\n\n[settings]\n; the name\nname=\"Old\"\n\n[webRtc]\nport=40000\n";
        let out = set_line(text, "settings", "name", "\"New\"", Some("ignored"));
        assert_eq!(
            out,
            "; mine\n[server]\nport=4991\n\n[settings]\n; the name\nname=\"New\"\n\n[webRtc]\nport=40000\n"
        );
    }

    #[test]
    fn adds_missing_keys_and_sections() {
        let text = "[server]\nport=4991\n\n[settings]\nname=\"A\"\n\n[webRtc]\nport=1\n";
        let out = set_line(text, "settings", "enableSearch", "true", Some("Search."));
        assert!(out.contains("name=\"A\"\n; Search.\nenableSearch=true\n\n[webRtc]"));
        let out = set_line(&out, "storage", "storageQuota", "0", None);
        assert!(out.ends_with("port=1\n\n[storage]\nstorageQuota=0\n"));
    }

    #[test]
    fn does_not_match_a_longer_key() {
        let text = "[settings]\nnameplate=1\n";
        let out = set_line(text, "settings", "name", "\"x\"", None);
        assert_eq!(out, "[settings]\nnameplate=1\nname=\"x\"\n");
    }

    #[test]
    fn quoted_text_round_trips_through_the_ini_reader() {
        let original = "A \"quoted\" ; # = name\\ with\nbreak";
        let text = format!(
            "[settings]\nname={}\n",
            format_value(&Value::from(original))
        );
        let ini = ini::Ini::load_from_str(&text).unwrap();
        assert_eq!(ini.get_from(Some("settings"), "name"), Some(original));
    }
}
