//! Local activity detection. Called only after the member opts in to Dynamic.
use accordance_api::types::MemberActivity;

pub async fn detect() -> MemberActivity {
    #[cfg(target_os = "linux")]
    {
        let game = tokio::task::spawn_blocking(linux::game)
            .await
            .ok()
            .flatten();
        if game.is_some() {
            return MemberActivity { game, music: None };
        }
        let music = tokio::time::timeout(std::time::Duration::from_secs(2), linux::spotify())
            .await
            .ok()
            .flatten();
        MemberActivity { game, music }
    }
    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(windows_activity::detect)
            .await
            .unwrap_or_default()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    MemberActivity::default()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{fs, io::Read, os::unix::fs::MetadataExt, path::Path};

    pub(super) async fn spotify() -> Option<String> {
        use zbus::zvariant::OwnedValue;
        let bus = zbus::Connection::session().await.ok()?;
        let player = zbus::Proxy::new(
            &bus,
            "org.mpris.MediaPlayer2.spotify",
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        )
        .await
        .ok()?;
        if player
            .get_property::<String>("PlaybackStatus")
            .await
            .ok()?
            .as_str()
            != "Playing"
        {
            return None;
        }
        let mut metadata = player
            .get_property::<std::collections::HashMap<String, OwnedValue>>("Metadata")
            .await
            .ok()?;
        let title = String::try_from(metadata.remove("xesam:title")?).ok()?;
        let artists = metadata
            .remove("xesam:artist")
            .and_then(|artists| Vec::<String>::try_from(artists).ok())
            .unwrap_or_default();
        Some(if artists.is_empty() {
            title
        } else {
            format!("{title} · {}", artists.join(", "))
        })
    }

    pub(super) fn game() -> Option<String> {
        let uid = fs::metadata("/proc/self").ok()?.uid();
        let mut known_game = None;
        for process in fs::read_dir("/proc").ok()?.flatten().take(4096) {
            if !process
                .file_name()
                .as_encoded_bytes()
                .iter()
                .all(u8::is_ascii_digit)
            {
                continue;
            }
            let path = process.path();
            if !process
                .metadata()
                .is_ok_and(|metadata| metadata.uid() == uid)
            {
                continue;
            }
            if let Some(name) = steam_game(&path) {
                return Some(name);
            }
            if known_game.is_none() {
                known_game = fs::read_link(path.join("exe"))
                    .ok()
                    .and_then(|exe| super::known_game(exe.file_name()?.to_str()?));
            }
        }
        known_game
    }

    fn steam_game(process: &Path) -> Option<String> {
        let mut env = Vec::new();
        fs::File::open(process.join("environ"))
            .ok()?
            .take(128 * 1024)
            .read_to_end(&mut env)
            .ok()?;
        let app_id = env
            .split(|byte| *byte == 0)
            .find_map(|entry| entry.strip_prefix(b"SteamAppId="))
            .and_then(|bytes| std::str::from_utf8(bytes).ok())?
            .parse::<u32>()
            .ok()
            .filter(|&id| id != 0)?;
        let cwd = fs::read_link(process.join("cwd")).ok();
        let exe = fs::read_link(process.join("exe")).ok();
        let home = dirs::home_dir()?;
        let default_libraries = [
            home.join(".steam/steam/steamapps"),
            home.join(".local/share/Steam/steamapps"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps"),
        ];
        for library in cwd
            .iter()
            .chain(exe.iter())
            .flat_map(|path| path.ancestors())
            .filter(|path| path.file_name().is_some_and(|name| name == "steamapps"))
            .chain(default_libraries.iter().map(std::path::PathBuf::as_path))
        {
            if let Some(name) = super::steam_name(library, app_id) {
                return Some(name);
            }
        }
        None
    }
}

#[cfg(any(target_os = "linux", windows))]
fn steam_name(library: &std::path::Path, app_id: u32) -> Option<String> {
    let manifest =
        std::fs::read_to_string(library.join(format!("appmanifest_{app_id}.acf"))).ok()?;
    manifest.lines().find_map(|line| {
        let name = line
            .trim()
            .strip_prefix("\"name\"")?
            .trim()
            .strip_prefix('"')?
            .strip_suffix('"')?;
        (!name.trim().is_empty()).then(|| name.to_owned())
    })
}

#[cfg(any(target_os = "linux", windows))]
fn known_game(executable: &str) -> Option<String> {
    let name = executable.to_ascii_lowercase();
    match name.trim_end_matches(".exe") {
        "minecraft" => Some("Minecraft"),
        "minetest" | "luanti" => Some("Luanti"),
        "veloren-voxygen" => Some("Veloren"),
        "openmw" => Some("OpenMW"),
        "factorio" => Some("Factorio"),
        "supertuxkart" => Some("SuperTuxKart"),
        _ => None,
    }
    .map(str::to_owned)
}

#[cfg(windows)]
mod windows_activity {
    use super::{MemberActivity, steam_name};
    use std::{fs, path::PathBuf};
    use windows::{
        Media::Control::{
            GlobalSystemMediaTransportControlsSessionManager as Manager,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
        },
        Win32::Foundation::CloseHandle,
        Win32::System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
            RemoteDesktop::ProcessIdToSessionId,
            Threading::GetCurrentProcessId,
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        core::w,
    };

    pub(super) fn detect() -> MemberActivity {
        let game = steam_game().or_else(running_game);
        if game.is_some() {
            return MemberActivity { game, music: None };
        }
        // This worker owns its WinRT apartment for the lifetime of the media objects.
        let music = if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
            let result = spotify().ok().flatten();
            unsafe { RoUninitialize() };
            result
        } else {
            None
        };
        MemberActivity { game, music }
    }

    fn running_game() -> Option<String> {
        let mut own_session = 0;
        // Restrict detection to processes from the current interactive session.
        unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut own_session) }.ok()?;
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
        let result = (|| {
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            unsafe { Process32FirstW(snapshot, &mut entry) }.ok()?;
            for _ in 0..4096 {
                let name = String::from_utf16_lossy(&entry.szExeFile);
                if let Some(game) = super::known_game(name.trim_end_matches('\0')) {
                    let mut session = 0;
                    if unsafe { ProcessIdToSessionId(entry.th32ProcessID, &mut session) }.is_ok()
                        && session == own_session
                    {
                        return Some(game);
                    }
                }
                if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
                    break;
                }
            }
            None
        })();
        let _ = unsafe { CloseHandle(snapshot) };
        result
    }

    fn spotify() -> windows::core::Result<Option<String>> {
        let sessions = Manager::RequestAsync()?.get()?.GetSessions()?;
        for index in 0..sessions.Size()? {
            let session = sessions.GetAt(index)?;
            if !session
                .SourceAppUserModelId()?
                .to_string()
                .to_ascii_lowercase()
                .contains("spotify")
                || session.GetPlaybackInfo()?.PlaybackStatus()? != PlaybackStatus::Playing
            {
                continue;
            }
            let properties = session.TryGetMediaPropertiesAsync()?.get()?;
            let title = properties.Title()?.to_string();
            let artist = properties.Artist()?.to_string();
            return Ok((!title.is_empty()).then(|| {
                if artist.is_empty() {
                    title
                } else {
                    format!("{title} · {artist}")
                }
            }));
        }
        Ok(None)
    }

    fn steam_game() -> Option<String> {
        let key = w!("Software\\Valve\\Steam");
        let mut app_id = 0_u32;
        let mut size = 4;
        // Both registry calls have fixed-size writable buffers and restrict the field type.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("RunningAppID"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut app_id as *mut u32).cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        if app_id == 0 {
            return None;
        }

        let mut path = [0_u16; 1024];
        let mut size = size_of_val(&path) as u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                w!("SteamPath"),
                RRF_RT_REG_SZ,
                None,
                Some(path.as_mut_ptr().cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        let length = path.iter().position(|&ch| ch == 0)?;
        let steamapps = PathBuf::from(String::from_utf16(&path[..length]).ok()?).join("steamapps");
        steam_name(&steamapps, app_id).or_else(|| {
            let libraries = fs::read_to_string(steamapps.join("libraryfolders.vdf")).ok()?;
            libraries
                .lines()
                .filter_map(|line| {
                    let path = line
                        .trim()
                        .strip_prefix("\"path\"")?
                        .trim()
                        .strip_prefix('"')?
                        .strip_suffix('"')?;
                    Some(PathBuf::from(path.replace("\\\\", "\\")).join("steamapps"))
                })
                .find_map(|library| steam_name(&library, app_id))
        })
    }
}
