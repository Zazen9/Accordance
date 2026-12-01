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

pub async fn load() -> Option<SavedSignIn> {
    store::read()
        .await
        .and_then(|text| SavedSignIn::from_json(&text))
}

/// a failed save only logs: the session itself still works, the next launch asks again
pub async fn save(saved: SavedSignIn) {
    let Ok(text) = serde_json::to_string(&saved) else {
        return;
    };

    if let Err(error) = store::write(text).await {
        eprintln!("sign-in not saved: {error}");
    }
}

pub async fn clear() {
    store::remove().await;
}

#[cfg(target_arch = "wasm32")]
mod store {
    const KEY: &str = "accordance-rs-sign-in";

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    pub async fn read() -> Option<String> {
        storage()?.get_item(KEY).ok()?
    }

    pub async fn write(text: String) -> Result<(), String> {
        storage()
            .ok_or("no localStorage")?
            .set_item(KEY, &text)
            .map_err(|_| "localStorage refused the write".to_owned())
    }

    pub async fn remove() {
        if let Some(storage) = storage() {
            let _ = storage.remove_item(KEY);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod store {
    use std::{fs, io, path::PathBuf};

    // tests use their own entry and file, so they never touch a real saved sign-in
    const SERVICE: &str = if cfg!(test) {
        "accordance-rs-test"
    } else {
        "accordance-rs"
    };
    const ACCOUNT: &str = "sign-in";
    const FILE: &str = if cfg!(test) {
        "sign-in-test.json"
    } else {
        "sign-in.json"
    };

    /// the credential store and the fallback file can both block (a D-Bus round trip,
    /// a keyring unlock prompt), so they run on a blocking thread
    async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        tokio::task::spawn_blocking(work)
            .await
            .expect("sign-in store task panicked")
    }

    fn entry() -> Option<keyring::Entry> {
        keyring::Entry::new(SERVICE, ACCOUNT).ok()
    }

    pub(super) fn path() -> Option<PathBuf> {
        Some(
            dirs::config_dir()?
                .join("accordance-rs")
                .join(FILE),
        )
    }

    pub async fn read() -> Option<String> {
        blocking(|| {
            if let Some(entry) = entry()
                && let Ok(text) = entry.get_password()
            {
                return Some(text);
            }

            fs::read_to_string(path()?).ok()
        })
        .await
    }

    /// the credential store first; the file only when there is none, and then the
    /// other copy is removed so a stale one never wins on the next read
    pub async fn write(text: String) -> Result<(), String> {
        blocking(move || {
            let stored = entry().map(|entry| entry.set_password(&text));

            match stored {
                Some(Ok(())) => {
                    if let Some(path) = path() {
                        let _ = fs::remove_file(path);
                    }

                    Ok(())
                }
                failed => {
                    if let Some(Err(error)) = failed {
                        eprintln!("no credential store ({error}); saving sign-in to a file");
                    }

                    write_private_file(&text).map_err(|error| error.to_string())
                }
            }
        })
        .await
    }

    pub async fn remove() {
        blocking(|| {
            if let Some(entry) = entry() {
                let _ = entry.delete_credential();
            }

            if let Some(path) = path() {
                let _ = fs::remove_file(path);
            }
        })
        .await;
    }

    /// created readable and writable by the user only, through a temporary file so a
    /// crash mid-write cannot leave half a file
    pub(super) fn write_private_file(text: &str) -> io::Result<()> {
        let path = path().ok_or_else(|| io::Error::other("no config directory"))?;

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
        clear().await;
        assert_eq!(load().await, None);

        save(sample()).await;
        assert_eq!(load().await, Some(sample()));

        clear().await;
        assert_eq!(load().await, None);
    }

    #[cfg(unix)]
    #[test]
    fn fallback_file_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let text = serde_json::to_string(&sample()).unwrap();
        store::write_private_file(&text).unwrap();

        let path = store::path().unwrap();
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
