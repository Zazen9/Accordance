//! The saved sign-in: the server address and the token from the last sign-in, so the app
//! connects on launch without asking again. Only "Sign out" (or the server refusing the
//! token, a kick or a ban) clears it. The password is never saved; the token is renewed
//! on every connect (`users.renewToken`), so it lasts as long as the app is used at
//! least once per token lifetime (30 days on the reference server).
//!
//! Desktop keeps it in the OS credential store (Secret Service on Linux, Credential
//! Manager on Windows, Keychain on macOS). Where there is none, such as a Linux desktop
//! without a keyring daemon, it falls back to `<config dir>/accordance-rs/sign-in.json`,
//! readable only by the user. The web keeps it in `localStorage`, under its own key so it
//! never meets the React client's on the same origin.
//!
//! Each server has its own entry, so a token is only ever read for the server that issued
//! it. The list of saved servers (addresses and names, no secrets) is one more entry.
//!
//! Every function here may block on the credential store: call them off the UI thread
//! (`load`, `save` and `clear` are async for that reason).

use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSignIn {
    pub address: String,
    pub token: String,
}

// never print the token
impl std::fmt::Debug for SavedSignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedSignIn")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl SavedSignIn {
    fn from_json(text: &str) -> Option<Self> {
        serde_json::from_str::<Self>(text)
            .ok()
            .filter(|saved| !saved.address.is_empty() && !saved.token.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedServer {
    pub address: String,
    pub name: String,
}

/// the servers in the picker, and the one to open at launch
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedServers {
    pub active: Option<String>,
    pub servers: Vec<SavedServer>,
}

impl SavedServers {
    /// adds a server, or updates its name, and makes it the one opened at launch
    pub fn open(&mut self, address: &str, name: &str) {
        self.active = Some(address.to_owned());
        match self.servers.iter_mut().find(|s| s.address == address) {
            Some(server) => server.name = name.to_owned(),
            None => self.servers.push(SavedServer {
                address: address.to_owned(),
                name: name.to_owned(),
            }),
        }
    }

    pub fn remove(&mut self, address: &str) {
        self.servers.retain(|server| server.address != address);
        if self.active.as_deref() == Some(address) {
            self.active = None;
        }
    }
}

const LIST: &str = "servers";
/// where builds with a single server kept its sign-in
const SINGLE: &str = "sign-in";

fn key(address: &str) -> String {
    format!("{SINGLE}:{address}")
}

/// the saved servers; a single server's sign-in from an older build is moved over once
pub async fn load_servers() -> SavedServers {
    if let Some(text) = store::read(LIST).await
        && let Ok(servers) = serde_json::from_str(&text)
    {
        return servers;
    }

    let mut servers = SavedServers::default();
    if let Some(saved) = store::read(SINGLE)
        .await
        .and_then(|text| SavedSignIn::from_json(&text))
    {
        // its name is not known until it connects
        servers.open(&saved.address, &saved.address);
        // keep the old copy unless both new entries were written
        if save(saved).await && save_servers(&servers).await {
            store::remove(SINGLE).await;
        }
    }
    servers
}

pub async fn save_servers(servers: &SavedServers) -> bool {
    let Ok(text) = serde_json::to_string(servers) else {
        return false;
    };
    let result = store::write(LIST, text).await;
    if let Err(error) = &result {
        eprintln!("server list not saved: {error}");
    }
    result.is_ok()
}

pub async fn load(address: &str) -> Option<SavedSignIn> {
    store::read(&key(address))
        .await
        .and_then(|text| SavedSignIn::from_json(&text))
        .filter(|saved| saved.address == address)
}

/// a failed save only logs: the session itself still works, the next launch asks again
pub async fn save(saved: SavedSignIn) -> bool {
    let Ok(text) = serde_json::to_string(&saved) else {
        return false;
    };
    let result = store::write(&key(&saved.address), text).await;
    if let Err(error) = &result {
        eprintln!("sign-in not saved: {error}");
    }
    result.is_ok()
}

/// clears a sign-in the server rejected, unless a newer one was saved meanwhile
pub async fn clear_rejected(address: &str, token: &str) {
    if load(address)
        .await
        .is_some_and(|saved| saved.token == token)
    {
        clear(address).await;
    }
}

pub async fn clear(address: &str) {
    store::remove(&key(address)).await;
}

#[cfg(target_arch = "wasm32")]
mod store {
    fn storage_key(key: &str) -> String {
        // "accordance-rs-sign-in" is also what single-server builds used
        format!("accordance-rs-{key}")
    }

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    pub async fn read(key: &str) -> Option<String> {
        storage()?.get_item(&storage_key(key)).ok()?
    }

    pub async fn write(key: &str, text: String) -> Result<(), String> {
        storage()
            .ok_or("no localStorage")?
            .set_item(&storage_key(key), &text)
            .map_err(|_| "localStorage refused the write".to_owned())
    }

    pub async fn remove(key: &str) {
        if let Some(storage) = storage() {
            let _ = storage.remove_item(&storage_key(key));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod store {
    use std::{fs, io, path::PathBuf, sync::Mutex};

    // tests use their own entry and file, so they never touch a real saved sign-in
    const SERVICE: &str = if cfg!(test) {
        "accordance-rs-test"
    } else {
        "accordance-rs"
    };

    /// one store operation at a time, so a sign-out's removal waits for a save already
    /// running instead of being undone by it
    static STORE: Mutex<()> = Mutex::new(());

    /// the credential store and the fallback file can both block (a D-Bus round trip,
    /// a keyring unlock prompt), so they run on a blocking thread
    async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        tokio::task::spawn_blocking(move || {
            let _one = STORE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            work()
        })
        .await
        .expect("sign-in store task panicked")
    }

    fn entry(key: &str) -> Option<keyring::Entry> {
        keyring::Entry::new(SERVICE, key).ok()
    }

    pub(super) fn path(key: &str) -> Option<PathBuf> {
        // the key holds an address, so spell out what a file name cannot hold
        let mut name = String::new();
        for c in key.chars() {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                name.push(c);
            } else {
                name.push_str(&format!("_{:x}_", c as u32));
            }
        }
        let test = if cfg!(test) { "-test" } else { "" };
        Some(
            dirs::config_dir()?
                .join("accordance-rs")
                .join(format!("{name}{test}.json")),
        )
    }

    pub async fn read(key: &str) -> Option<String> {
        let key = key.to_owned();
        blocking(move || {
            if let Some(entry) = entry(&key)
                && let Ok(text) = entry.get_password()
            {
                return Some(text);
            }

            fs::read_to_string(path(&key)?).ok()
        })
        .await
    }

    /// the credential store first; the file only when there is none, and then the
    /// other copy is removed so a stale one never wins on the next read
    pub async fn write(key: &str, text: String) -> Result<(), String> {
        let key = key.to_owned();
        blocking(move || {
            let stored = entry(&key).map(|entry| entry.set_password(&text));

            match stored {
                Some(Ok(())) => {
                    if let Some(path) = path(&key) {
                        let _ = fs::remove_file(path);
                    }

                    Ok(())
                }
                failed => {
                    if let Some(Err(error)) = failed {
                        eprintln!("no credential store ({error}); saving sign-in to a file");
                        // an older copy here would win over the file on the next read
                        if let Some(entry) = entry(&key) {
                            let _ = entry.delete_credential();
                        }
                    }

                    write_private_file(&key, &text).map_err(|error| error.to_string())
                }
            }
        })
        .await
    }

    pub async fn remove(key: &str) {
        let key = key.to_owned();
        blocking(move || {
            if let Some(entry) = entry(&key) {
                let _ = entry.delete_credential();
            }

            if let Some(path) = path(&key) {
                let _ = fs::remove_file(path);
            }
        })
        .await;
    }

    /// created readable and writable by the user only, through a temporary file so a
    /// crash mid-write cannot leave half a file
    pub(super) fn write_private_file(key: &str, text: &str) -> io::Result<()> {
        let path = path(key).ok_or_else(|| io::Error::other("no config directory"))?;

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let temporary = path.with_extension("json.tmp");
        let _ = fs::remove_file(&temporary);

        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        {
            use std::io::Write;
            let mut file = options.open(&temporary)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }

        fs::rename(&temporary, &path)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn sample() -> SavedSignIn {
        SavedSignIn {
            address: "http://127.0.0.1:4995".into(),
            token: "test-token".into(),
        }
    }

    /// round trip through whichever store this machine has (a real credential store
    /// where one runs), then clear
    #[tokio::test]
    async fn saves_loads_and_clears() {
        let address = sample().address;
        let other = SavedSignIn {
            address: "https://other.example".into(),
            token: "other-token".into(),
        };
        clear(&address).await;
        clear(&other.address).await;
        assert_eq!(load(&address).await, None);

        assert!(save(sample()).await);
        assert!(save(other.clone()).await);
        assert_eq!(load(&address).await, Some(sample()));

        // a rejected older token does not cost the newer sign-in
        clear_rejected(&address, "older-token").await;
        assert_eq!(load(&address).await, Some(sample()));

        // signing out of one server keeps the other's sign-in
        clear(&address).await;
        assert_eq!(load(&address).await, None);
        assert_eq!(load(&other.address).await, Some(other.clone()));
        clear_rejected(&other.address, &other.token).await;
        assert_eq!(load(&other.address).await, None);
    }

    #[tokio::test]
    async fn moves_a_single_server_sign_in_over() {
        let old = SavedSignIn {
            address: "https://old.example".into(),
            token: "old-token".into(),
        };
        store::remove(LIST).await;
        store::write(SINGLE, serde_json::to_string(&old).unwrap())
            .await
            .unwrap();

        let servers = load_servers().await;
        assert_eq!(servers.active.as_deref(), Some("https://old.example"));
        assert_eq!(servers.servers.len(), 1);
        assert_eq!(load(&old.address).await, Some(old.clone()));
        assert_eq!(store::read(SINGLE).await, None);
        assert_eq!(load_servers().await, servers);

        store::remove(LIST).await;
        clear(&old.address).await;
    }

    #[test]
    fn server_list_opens_and_removes() {
        let mut list = SavedServers::default();
        list.open("https://a", "A");
        list.open("https://b", "B");
        list.open("https://a", "A2");
        assert_eq!(list.active.as_deref(), Some("https://a"));
        assert_eq!(list.servers.len(), 2);
        assert_eq!(list.servers[0].name, "A2");

        list.remove("https://b");
        assert_eq!(list.active.as_deref(), Some("https://a"));
        list.remove("https://a");
        assert_eq!(list, SavedServers::default());
    }

    #[cfg(unix)]
    #[test]
    fn fallback_file_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let text = serde_json::to_string(&sample()).unwrap();
        store::write_private_file("file-test", &text).unwrap();

        let path = store::path("file-test").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(
            SavedSignIn::from_json(&std::fs::read_to_string(&path).unwrap()),
            Some(sample())
        );

        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn debug_hides_the_token() {
        assert!(!format!("{:?}", sample()).contains("test-token"));
    }
}
