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

use crate::{
    publishers,
    state::AppState,
    trpc::{self, TrpcError},
};
use serde_json::{Map, Value};
use std::{
    io::{self, Write},
    path::Path,
    sync::OnceLock,
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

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
        "When the server quota is full: delete (attachments at least 60 days old) or prevent (uploads refused).",
    ),
    (
        "storage",
        "storageSignedUrlsTtlSeconds",
        "How long a signed file link works, in seconds.",
    ),
    (
        "storage",
        "storageSignedUrlsIncludeAssets",
        "Also sign avatars, banners and emojis.",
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

#[derive(Default)]
pub struct SettingsFile {
    updates: OnceLock<mpsc::Sender<Update>>,
}

struct Update {
    values: Map<String, Value>,
    result: oneshot::Sender<Result<(), TrpcError>>,
}

impl SettingsFile {
    pub async fn update(&self, values: &Map<String, Value>) -> Result<(), TrpcError> {
        let (result, reply) = oneshot::channel();
        let unavailable = || TrpcError::new("INTERNAL_SERVER_ERROR", "Settings writer unavailable");
        let sender = self.updates.get().ok_or_else(unavailable)?;
        sender
            .send(Update {
                values: values.clone(),
                result,
            })
            .await
            .map_err(|_| unavailable())?;
        reply.await.map_err(|_| unavailable())?
    }
}

/// Only an absent file may be created. Never replace a symlink, directory,
/// unreadable file or invalid text with an empty configuration.
fn read(path: &Path) -> io::Result<Option<String>> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
        Ok(meta) if !meta.is_file() => Err(io::Error::other("config.ini is not a regular file")),
        Ok(_) => std::fs::read_to_string(path).map(Some),
    }
}

fn parse(text: &str) -> io::Result<ini::Ini> {
    ini::Ini::load_from_str(text)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid config.ini syntax"))
}

struct Replacement {
    file: tempfile::NamedTempFile,
    original: Option<String>,
}

impl Replacement {
    fn prepare(path: &Path, original: Option<String>, text: &str) -> io::Result<Self> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        file.write_all(text.as_bytes())?;
        if original.is_some() {
            // A writable directory alone must not let us edit a read-only config.
            let target = std::fs::OpenOptions::new().write(true).open(path)?;
            let permissions = target.metadata()?.permissions();
            if permissions.readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "read-only config.ini",
                ));
            }
            file.as_file().set_permissions(permissions)?;
        }
        file.as_file().sync_all()?;
        Ok(Self { file, original })
    }

    fn install(self, path: &Path) -> io::Result<()> {
        if self.original.is_some() {
            if read(path)? != self.original {
                return Err(io::Error::other(
                    "config.ini changed during save, retry the update",
                ));
            }
            self.file.persist(path).map_err(|e| e.error)?;
        } else {
            self.file.persist_noclobber(path).map_err(|e| e.error)?;
        }
        #[cfg(unix)]
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::File::open(parent).and_then(|dir| dir.sync_all())
        {
            // The replacement is already visible. Finish the database commit.
            tracing::warn!("config.ini directory sync failed: {error}");
        }
        Ok(())
    }
}

pub(crate) fn create(path: &Path, text: &str) -> io::Result<()> {
    Replacement::prepare(path, None, text)?.install(path)
}

fn prepare_update(path: &Path, values: &Map<String, Value>) -> io::Result<Replacement> {
    let original = read(path)?;
    let mut text = original.clone().unwrap_or_default();
    parse(&text)?;
    for (section, key, _) in ENTRIES {
        if let Some(value) = values.get(*key) {
            text = set_line(&text, section, key, &format_value(value), None);
        }
    }
    Replacement::prepare(path, original, &text)
}

async fn save(
    pool: &sqlx::SqlitePool,
    path: &Path,
    values: Map<String, Value>,
) -> Result<(), TrpcError> {
    let mirrored = ENTRIES.iter().any(|(_, key, _)| values.contains_key(*key));
    let replacement = if mirrored {
        let path = path.to_owned();
        let fields = values.clone();
        Some(
            tokio::task::spawn_blocking(move || prepare_update(&path, &fields))
                .await
                .map_err(TrpcError::internal)?
                .map_err(TrpcError::internal)?,
        )
    } else {
        None
    };

    let mut transaction = pool.begin().await?;
    trpc::update_settings_row(&mut transaction, &values).await?;
    if let Some(replacement) = replacement {
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || replacement.install(&path))
            .await
            .map_err(TrpcError::internal)?
            .map_err(TrpcError::internal)?;
    }
    // If interrupted after rename, the next file scan or restart reapplies it.
    transaction.commit().await?;
    Ok(())
}

fn fill_missing(path: &Path, settings: &Map<String, Value>) -> io::Result<()> {
    let original = read(path)?;
    let mut text = original.clone().unwrap_or_default();
    let ini = parse(&text)?;
    for (section, key, comment) in ENTRIES {
        if ini.get_from(Some(*section), key).is_none() {
            let current = settings.get(*key).unwrap_or(&Value::Null);
            text = set_line(&text, section, key, &format_value(current), Some(comment));
        }
    }
    if original.as_deref() != Some(&text) {
        Replacement::prepare(path, original, &text)?.install(path)?;
    }
    Ok(())
}

/// One task orders panel writes and file reloads, even if a caller disconnects.
/// Keep the last applied contents so a panel save cannot mask a pending edit
/// to a different key or an edit with the same modification time.
pub async fn start(state: &AppState) -> Result<(), String> {
    let settings = crate::settings::get(state)
        .await
        .map_err(|error| format!("server settings: {error}"))?;
    let path = state.paths.config_ini.clone();
    if let Err(error) = tokio::task::spawn_blocking(move || fill_missing(&path, &settings))
        .await
        .map_err(|e| e.to_string())?
    {
        tracing::warn!("config.ini: settings not added: {error}");
    }
    let mut seen = None;
    refresh(state, &mut seen, false).await;
    let (sender, mut updates) = mpsc::channel(32);
    state
        .settings_file
        .updates
        .set(sender)
        .map_err(|_| "settings writer already running")?;
    let worker = state.clone();
    state.tasks.spawn(async move {
        let mut tick = tokio::time::interval(WATCH_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        tick.tick().await;
        loop {
            tokio::select! {
                _ = worker.shutdown.cancelled(), if !updates.is_closed() => updates.close(),
                _ = tick.tick() => refresh(&worker, &mut seen, true).await,
                update = updates.recv() => {
                    let Some(update) = update else { break };
                    let result = save(&worker.pool, &worker.paths.config_ini, update.values).await;
                    // Even a quick external revert to the previous contents is an edit.
                    seen = None;
                    let _ = update.result.send(result);
                }
            }
        }
    });
    Ok(())
}

async fn refresh(state: &AppState, seen: &mut Option<String>, publish: bool) {
    let path = state.paths.config_ini.clone();
    let text = match tokio::task::spawn_blocking(move || read(&path)).await {
        Ok(Ok(text)) => text,
        Ok(Err(error)) => {
            tracing::warn!("config.ini unreadable: {error}");
            return;
        }
        Err(error) => {
            tracing::error!("config.ini reader: {error}");
            return;
        }
    };
    if text == *seen {
        return;
    }
    if let Some(text) = text.as_deref()
        && let Err(error) = apply(state, text, publish).await
    {
        tracing::warn!("config.ini settings not applied: {}", error.message);
        return;
    }
    *seen = text;
}

async fn apply(state: &AppState, text: &str, publish: bool) -> Result<(), TrpcError> {
    let ini = parse(text).map_err(TrpcError::internal)?;
    let current = crate::settings::get(state).await?;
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
    if !values.is_empty() {
        let mut connection = state.pool.acquire().await?;
        trpc::update_settings_row(&mut connection, &values).await?;
        drop(connection);
        tracing::info!(
            "config.ini applied: {}",
            values.keys().cloned().collect::<Vec<_>>().join(", ")
        );
        if publish {
            publishers::publish_settings(state).await?;
        }
    }
    Ok(())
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
    fn unreadable_config_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.ini");
        let original = b"[server]\nport=4991\n; invalid UTF-8 \xff\n";
        std::fs::write(&path, original).unwrap();
        let values = Map::from_iter([("name".into(), Value::from("New"))]);
        assert!(prepare_update(&path, &values).is_err());
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn interrupted_or_stale_replacement_preserves_the_live_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.ini");
        let values = Map::from_iter([("name".into(), Value::from("New"))]);
        let original = "; preserved\n[settings]\nname=Old\n";
        let pending = prepare_update(&path, &values).unwrap();
        create(&path, original).unwrap();
        assert!(pending.install(&path).is_err());
        drop(prepare_update(&path, &values).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let pending = prepare_update(&path, &values).unwrap();
        let edit = format!("{original}\n[server]\nport=4992\n");
        std::fs::write(&path, &edit).unwrap();
        assert!(pending.install(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edit);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn replacement_preserves_permissions_and_refuses_links_and_read_only_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.ini");
        let values = Map::from_iter([("name".into(), Value::from("New"))]);
        create(&path, "[settings]\nname=Old\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        prepare_update(&path, &values)
            .unwrap()
            .install(&path)
            .unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o640);
        let link = dir.path().join("link.ini");
        symlink(&path, &link).unwrap();
        assert!(prepare_update(&link, &values).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o440)).unwrap();
        assert!(prepare_update(&path, &values).is_err());
    }

    #[tokio::test]
    async fn failed_file_or_sql_update_keeps_the_previous_values() {
        let pool = crate::db::memory().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.ini");
        let values = |name| Map::from_iter([("name".into(), Value::from(name))]);
        save(&pool, &path, values("Original")).await.unwrap();

        let malformed = "[settings\nname=Broken";
        std::fs::write(&path, malformed).unwrap();
        assert!(save(&pool, &path, values("New")).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), malformed);
        let name: String = sqlx::query_scalar("SELECT name FROM settings")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(name, "Original");

        let original = "[settings]\nname=Original\n";
        std::fs::write(&path, original).unwrap();
        sqlx::query("CREATE TRIGGER refuse BEFORE UPDATE ON settings BEGIN SELECT RAISE(ABORT, 'test refusal'); END")
            .execute(&pool).await.unwrap();
        assert!(save(&pool, &path, values("New")).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn panel_saves_and_file_edits_converge() {
        let state = crate::state::test_state().await;
        std::fs::create_dir_all(&state.paths.data).unwrap();
        let path = &state.paths.config_ini;
        create(path, "; mine\n[server]\nport=4992\n").unwrap();
        // Simulate interruption after the rename but before the SQLite commit.
        let pending = Map::from_iter([("name".into(), Value::from("Recovered"))]);
        prepare_update(path, &pending)
            .unwrap()
            .install(path)
            .unwrap();
        start(&state).await.unwrap();
        assert_eq!(
            crate::settings::get(&state).await.unwrap()["name"],
            "Recovered"
        );
        let text = std::fs::read_to_string(path).unwrap();
        std::fs::write(
            path,
            set_line(&text, "settings", "description", "External", None),
        )
        .unwrap();

        let first = Map::from_iter([("name".into(), Value::from("First"))]);
        let second = Map::from_iter([("name".into(), Value::from("Second"))]);
        let (a, b) = tokio::join!(
            state.settings_file.update(&first),
            state.settings_file.update(&second)
        );
        a.unwrap();
        b.unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("; mine\n[server]\nport=4992"));
        let ini = parse(&text).unwrap();
        let saved = ini.get_from(Some("settings"), "name").unwrap();
        assert!(matches!(saved, "First" | "Second"));
        assert_eq!(crate::settings::get(&state).await.unwrap()["name"], saved);
        tokio::time::timeout(Duration::from_secs(6), async {
            while crate::settings::get(&state).await.unwrap()["description"] != "External" {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("watcher missed a pending edit");
        state.shutdown.cancel();
        state.tasks.close();
        state.tasks.wait().await;
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(&state.paths.data).unwrap();
    }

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
