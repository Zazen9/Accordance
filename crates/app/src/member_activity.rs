//! Local activity detection. Called only after the member opts in to Dynamic.
use accordance_api::types::MemberActivity;

pub async fn detect() -> MemberActivity {
    #[cfg(target_os = "linux")]
    {
        let game = tokio::task::spawn_blocking(linux::game)
            .await
            .ok()
            .flatten();
        if let Some((game, game_on_steam)) = game {
            return MemberActivity {
                game: Some(game),
                game_on_steam,
                music: None,
            };
        }
        let music = tokio::time::timeout(std::time::Duration::from_secs(2), linux::spotify())
            .await
            .ok()
            .flatten();
        MemberActivity {
            music,
            ..MemberActivity::default()
        }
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
    use std::{
        fs,
        io::Read,
        os::unix::fs::MetadataExt,
        path::{Path, PathBuf},
    };

    pub(super) async fn spotify() -> Option<String> {
        let bus = zbus::Connection::session().await.ok()?;
        let names = zbus::fdo::DBusProxy::new(&bus)
            .await
            .ok()?
            .list_names()
            .await
            .ok()?;
        let mut players: Vec<_> = names
            .iter()
            .map(|name| name.as_str())
            .filter(|name| spotify_service(name))
            .collect();
        players.sort_unstable();
        for service in players {
            if let Some(track) = spotify_track(&bus, service).await {
                return Some(track);
            }
        }
        None
    }

    fn spotify_service(name: &str) -> bool {
        name.strip_prefix("org.mpris.MediaPlayer2.spotify")
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('.'))
    }

    #[test]
    fn accepts_spotify_player_instances_only() {
        assert!(spotify_service("org.mpris.MediaPlayer2.spotify"));
        assert!(spotify_service("org.mpris.MediaPlayer2.spotify.instance42"));
        assert!(!spotify_service("org.mpris.MediaPlayer2.spotifyd"));
        assert!(!spotify_service("org.mpris.MediaPlayer2.chromium"));
    }

    async fn spotify_track(bus: &zbus::Connection, service: &str) -> Option<String> {
        use zbus::zvariant::OwnedValue;
        let player = zbus::Proxy::new(
            bus,
            service,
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
        let title = title.trim();
        if title.is_empty() {
            return None;
        }
        let artists = metadata
            .remove("xesam:artist")
            .and_then(|artists| Vec::<String>::try_from(artists).ok())
            .unwrap_or_default();
        Some(if artists.is_empty() {
            title.to_owned()
        } else {
            format!("{title} · {}", artists.join(", "))
        })
    }

    pub(super) fn game() -> Option<(String, bool)> {
        let uid = fs::metadata("/proc/self").ok()?.uid();
        let mut known_game = None;
        let steam_libraries: Vec<_> = dirs::home_dir()
            .into_iter()
            .flat_map(|home| {
                [
                    home.join(".steam/steam/steamapps"),
                    home.join(".local/share/Steam/steamapps"),
                    home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps"),
                ]
            })
            .filter(|path| path.is_dir())
            .flat_map(super::steam_libraries)
            .collect();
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
            if let Some(name) = steam_game(&path, &steam_libraries) {
                return Some((name, true));
            }
            if known_game.is_none() {
                known_game = fs::read_link(path.join("exe"))
                    .ok()
                    .and_then(|exe| super::known_game(exe.file_name()?.to_str()?));
            }
        }
        known_game.map(|name| (name, false))
    }

    fn steam_game(process: &Path, steam_libraries: &[PathBuf]) -> Option<String> {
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
        for library in cwd
            .iter()
            .chain(exe.iter())
            .flat_map(|path| path.ancestors())
            .filter(|path| path.file_name().is_some_and(|name| name == "steamapps"))
            .chain(steam_libraries.iter().map(PathBuf::as_path))
        {
            if let Some(name) = super::steam_name(library, app_id) {
                return Some(name);
            }
        }
        None
    }
}

#[cfg(any(target_os = "linux", windows))]
fn steam_libraries(steamapps: std::path::PathBuf) -> impl Iterator<Item = std::path::PathBuf> {
    let folders = std::fs::read_to_string(steamapps.join("libraryfolders.vdf")).unwrap_or_default();
    std::iter::once(steamapps).chain(parse_steam_libraries(&folders).collect::<Vec<_>>())
}

#[cfg(any(target_os = "linux", windows))]
fn parse_steam_libraries(folders: &str) -> impl Iterator<Item = std::path::PathBuf> + '_ {
    folders.lines().filter_map(|line| {
        let path = line
            .trim()
            .strip_prefix("\"path\"")?
            .trim()
            .strip_prefix('"')?
            .strip_suffix('"')?;
        Some(std::path::PathBuf::from(path.replace(r"\\", r"\")).join("steamapps"))
    })
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn reads_secondary_steam_libraries() {
    let folders = r#" "path" "/mnt/Games/Steam Library"
       "label" "Games"
       "path" "/home/player/External Steam" "#;
    let paths: Vec<_> = parse_steam_libraries(folders).collect();
    assert_eq!(
        paths,
        [
            std::path::PathBuf::from("/mnt/Games/Steam Library/steamapps"),
            std::path::PathBuf::from("/home/player/External Steam/steamapps"),
        ]
    );
}

#[cfg(any(target_os = "linux", windows))]
fn steam_name(library: &std::path::Path, app_id: u32) -> Option<String> {
    let manifest =
        std::fs::read_to_string(library.join(format!("appmanifest_{app_id}.acf"))).ok()?;
    manifest_value(&manifest, "\"name\"")
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned)
}

#[cfg(any(target_os = "linux", windows))]
fn manifest_value<'a>(manifest: &'a str, key: &str) -> Option<&'a str> {
    manifest.lines().find_map(|line| {
        line.trim()
            .strip_prefix(key)?
            .trim()
            .strip_prefix('"')?
            .strip_suffix('"')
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

#[cfg(any(windows, all(test, target_os = "linux")))]
use std::path::Path;

#[cfg(any(windows, all(test, target_os = "linux")))]
fn steam_install(image: &Path) -> Option<(&Path, &str)> {
    image.ancestors().skip(1).find_map(|dir| {
        let common = dir.parent()?;
        let library = common.parent()?;
        (common.file_name()?.to_str()?.eq_ignore_ascii_case("common")
            && library
                .file_name()?
                .to_str()?
                .eq_ignore_ascii_case("steamapps"))
        .then_some((library, dir.file_name()?.to_str()?))
    })
}

#[cfg(any(windows, all(test, target_os = "linux")))]
fn installed_steam_title(library: &Path, install_dir: &str) -> Option<String> {
    std::fs::read_dir(library)
        .ok()?
        .take(4096)
        .flatten()
        .find_map(|entry| {
            let filename = entry.file_name();
            filename
                .to_str()?
                .strip_prefix("appmanifest_")?
                .strip_suffix(".acf")?
                .parse::<u32>()
                .ok()?;
            let manifest = std::fs::read_to_string(entry.path()).ok()?;
            let installed = manifest_value(&manifest, "\"installdir\"")?;
            if !installed.eq_ignore_ascii_case(install_dir) {
                return None;
            }
            let title = manifest_value(&manifest, "\"name\"")?;
            (!title.trim().is_empty()).then(|| title.to_owned())
        })
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn resolves_executable_in_secondary_steam_library() {
    let root = tempfile::tempdir().unwrap();
    let library = root.path().join("steamapps");
    std::fs::create_dir(&library).unwrap();
    std::fs::write(
        library.join("appmanifest_42.acf"),
        "\"name\" \"Example Game\"\n\"installdir\" \"ExampleGame\"",
    )
    .unwrap();
    let image = library.join("common/examplegame/bin/example.exe");
    let (detected_library, install_dir) = steam_install(&image).unwrap();
    assert_eq!(detected_library, library);
    assert_eq!(
        installed_steam_title(detected_library, install_dir).as_deref(),
        Some("Example Game")
    );
    assert!(installed_steam_title(detected_library, "OtherGame").is_none());
    assert!(steam_install(&root.path().join("common/examplegame/example.exe")).is_none());
}

#[cfg(windows)]
mod windows_activity {
    use super::{MemberActivity, installed_steam_title, steam_install, steam_name};
    use std::{os::windows::ffi::OsStringExt, path::PathBuf};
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
            Threading::{
                GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        core::{PWSTR, w},
    };

    pub(super) fn detect() -> MemberActivity {
        let game = steam_game().map(|name| (name, true)).or_else(running_game);
        if let Some((game, game_on_steam)) = game {
            return MemberActivity {
                game: Some(game),
                game_on_steam,
                music: None,
            };
        }
        // This worker owns its WinRT apartment for the lifetime of the media objects.
        let music = if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok() {
            let result = spotify().ok().flatten();
            unsafe { RoUninitialize() };
            result
        } else {
            None
        };
        MemberActivity {
            music,
            ..MemberActivity::default()
        }
    }

    fn running_game() -> Option<(String, bool)> {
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
            let mut known_game = None;
            let mut steam_titles = std::collections::HashMap::new();
            let mut image = vec![0_u16; 32_768];
            for _ in 0..4096 {
                let mut session = 0;
                if unsafe { ProcessIdToSessionId(entry.th32ProcessID, &mut session) }.is_ok()
                    && session == own_session
                {
                    if let Some(path) = process_image(entry.th32ProcessID, &mut image) {
                        if let Some((library, install_dir)) = steam_install(&path) {
                            let title = steam_titles
                                .entry((library.to_owned(), install_dir.to_owned()))
                                .or_insert_with(|| installed_steam_title(library, install_dir));
                            if let Some(title) = title {
                                return Some((title.clone(), true));
                            }
                        }
                    }
                    if known_game.is_none() {
                        let name = String::from_utf16_lossy(&entry.szExeFile);
                        known_game = super::known_game(name.trim_end_matches('\0'));
                    }
                }
                if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
                    break;
                }
            }
            known_game.map(|name| (name, false))
        })();
        let _ = unsafe { CloseHandle(snapshot) };
        result
    }

    fn process_image(pid: u32, buffer: &mut [u16]) -> Option<PathBuf> {
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut length = buffer.len() as u32;
        let result = unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )
        };
        let _ = unsafe { CloseHandle(process) };
        result.ok()?;
        Some(std::ffi::OsString::from_wide(&buffer[..length as usize]).into())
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
        super::steam_libraries(steamapps).find_map(|library| steam_name(&library, app_id))
    }
}
