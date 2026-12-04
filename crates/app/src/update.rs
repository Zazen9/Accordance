//! Update checks and installs for the desktop app.
//!
//! Release builds ask GitHub's API for the project's releases at launch and every few
//! hours (Settings → About turns it off), and the workspace shows a notice when a newer
//! one exists. Installing downloads the release's file for this platform and its
//! SHA-256 checksum from the same release, checks it, then hands over:
//!
//! - Windows (installed by the installer): runs the new installer silently with
//!   `/RELAUNCH`, and quits; the installer waits for the app to close, then starts it.
//! - Linux AppImage: writes the new AppImage beside the running one, replaces it, starts
//!   it and quits.
//!
//! Other copies (development builds, a moved `accordance.exe`) only link to the release.
//! The installers are not signed yet, so the checksum is only as trustworthy as the
//! release it came from.

use crate::version::{RELEASE, VERSION};
use dioxus::prelude::*;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{io::Write, path::PathBuf, time::Duration};

const RELEASES_API: &str = "https://api.github.com/repos/Zazen9/Accordance/releases?per_page=30";
/// a generic name: GitHub's API refuses requests without one
const USER_AGENT: &str = "Accordance-updater";
/// between automatic checks
const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// before the first automatic check, so it does not compete with signing in
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(15);
/// between checks while a new release's files for this platform are still uploading
const UNREADY_RETRY: Duration = Duration::from_secs(5 * 60);
/// how many of those checks before the notice offers the release page instead
const UNREADY_RETRIES: u32 = 12;

/// a file attached to a release
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// a newer release than this build
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// its page on GitHub, with the release notes
    pub page: String,
    pub prerelease: bool,
    assets: Vec<Asset>,
}

/// where the update stands; shared through [`Updates`]
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading {
        release: Release,
        done: u64,
        total: u64,
    },
    /// the new version is starting; this one is about to quit
    Installing(Release),
    /// a check that failed (shown on the About page only)
    CheckFailed(String),
    /// an install that failed (shown in the workspace notice too)
    InstallFailed(Release, String),
}

/// the shared update state, provided by the app's root
#[derive(Clone, Copy)]
pub struct Updates(pub Signal<Status>);

/// a version whose notice was put off with "Later", until the app restarts
#[derive(Clone, Copy)]
pub struct Later(pub Signal<Option<Version>>);

/// how this copy can be updated
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// installed by the Windows installer, in the per-user programs folder
    #[cfg_attr(not(windows), allow(dead_code))]
    WindowsInstaller,
    /// an AppImage at this path
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    AppImage(PathBuf),
    /// anything else: the user downloads the new version themselves
    Manual,
}

/// this build's version; 0.0.0 if it does not parse (never expected)
pub fn current() -> Version {
    Version::parse(VERSION).unwrap_or_else(|_| Version::new(0, 0, 0))
}

pub fn install_kind() -> Install {
    #[cfg(windows)]
    {
        let installed = dirs::data_local_dir().map(|folder| folder.join("Programs\\Accordance"));
        let running = std::env::current_exe().ok().and_then(|exe| {
            exe.parent()
                .map(|folder| folder.to_string_lossy().to_lowercase())
        });

        if let (Some(installed), Some(running)) = (installed, running)
            && installed.to_string_lossy().to_lowercase() == running
            && cfg!(target_arch = "x86_64")
        {
            return Install::WindowsInstaller;
        }
    }

    #[cfg(target_os = "linux")]
    if let Some(path) = std::env::var_os("APPIMAGE").map(PathBuf::from)
        && path.is_file()
    {
        return Install::AppImage(path);
    }

    Install::Manual
}

/// the release file for this copy and the name of its checksum file
fn wanted_files(install: &Install) -> Option<(String, &'static str)> {
    match install {
        Install::WindowsInstaller => Some((
            "accordance-windows-x64-setup.exe".into(),
            "accordance-windows-x64-setup.exe.sha256",
        )),
        Install::AppImage(_) => {
            let arch = match std::env::consts::ARCH {
                "x86_64" => "x64",
                "aarch64" => "arm64",
                _ => return None,
            };

            Some((
                format!("accordance-linux-{arch}.AppImage"),
                "accordance-linux-SHA256SUMS",
            ))
        }
        Install::Manual => None,
    }
}

impl Release {
    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// whether this copy could install itself but the release lacks its files: the
    /// release workflows attach them minutes after the release is published
    pub fn awaiting_files(&self) -> bool {
        RELEASE && wanted_files(&install_kind()).is_some() && !self.installable()
    }

    /// whether this copy can install it itself
    pub fn installable(&self) -> bool {
        RELEASE
            && wanted_files(&install_kind()).is_some_and(|(file, sums)| {
                self.asset(&file).is_some() && self.asset(sums).is_some()
            })
    }
}

/// the newest release, if it is newer than this build
fn pick_newest(
    releases: Vec<GitHubRelease>,
    current: &Version,
    include_prereleases: bool,
) -> Option<Release> {
    releases
        .into_iter()
        .filter(|release| !release.draft && (include_prereleases || !release.prerelease))
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.trim_start_matches('v')).ok()?;

            (version > *current).then_some(Release {
                version,
                page: release.html_url,
                prerelease: release.prerelease,
                assets: release.assets,
            })
        })
        .max_by(|a, b| a.version.cmp(&b.version))
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| format!("could not start the update check: {error}"))
}

/// asks GitHub for the releases; `None` when this build is the newest
pub async fn latest(include_prereleases: bool) -> Result<Option<Release>, String> {
    let releases: Vec<GitHubRelease> = client()?
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("could not reach GitHub: {error}"))?
        .json()
        .await
        .map_err(|error| format!("GitHub's answer was not understood: {error}"))?;

    Ok(pick_newest(releases, &current(), include_prereleases))
}

/// checks once and records the answer, unless an install is under way
pub async fn check_now(status: Signal<Status>, include_prereleases: bool) {
    check(status, include_prereleases, true).await;
}

/// checks once and records the answer. With `show_unready` off, a release whose files
/// for this copy are not attached yet is not recorded, and this returns `true` so the
/// caller can check again soon.
async fn check(mut status: Signal<Status>, include_prereleases: bool, show_unready: bool) -> bool {
    let busy = |status: &Signal<Status>| {
        matches!(
            *status.peek(),
            Status::Downloading { .. } | Status::Installing(_)
        )
    };

    if busy(&status) {
        return false;
    }

    let before = status.peek().clone();
    status.set(Status::Checking);

    let answer = latest(include_prereleases).await;

    if busy(&status) {
        return false;
    }

    if !show_unready
        && let Ok(Some(release)) = &answer
        && release.awaiting_files()
    {
        status.set(before);
        return true;
    }

    status.set(match answer {
        Ok(Some(release)) => Status::Available(release),
        Ok(None) => Status::UpToDate,
        Err(error) => {
            eprintln!("update check failed: {error}");
            Status::CheckFailed(error)
        }
    });

    false
}

/// the automatic checks: soon after launch, then every few hours, while the setting is on.
/// A release found before its files for this copy are attached is checked again every few
/// minutes, so the notice offers "Update now" rather than the release page.
pub async fn run_checks(preferences: Signal<crate::prefs::Preferences>, status: Signal<Status>) {
    if !RELEASE {
        return;
    }

    crate::sleep(FIRST_CHECK_AFTER).await;

    let mut unready_checks = 0;

    loop {
        let settings = preferences.peek().updates.clone();
        let mut unready = false;

        if settings.check_automatically {
            let show_unready = unready_checks >= UNREADY_RETRIES;
            unready = check(status, settings.include_prereleases, show_unready).await;
        }

        if unready {
            unready_checks += 1;
            crate::sleep(UNREADY_RETRY).await;
        } else {
            unready_checks = 0;
            crate::sleep(INTERVAL).await;
        }
    }
}

/// the hash a checksum file gives for `name` (`sha256sum` lines: hash, spaces, name)
fn expected_hash(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let file = parts.next()?.trim_start_matches('*');

        (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// downloads, checks and starts the new version, then quits this one. Returns only on
/// failure
pub async fn install(release: Release, mut status: Signal<Status>) {
    let failed = |error: String| {
        eprintln!("update failed: {error}");
        Status::InstallFailed(release.clone(), error)
    };

    match download_and_start(&release, status).await {
        Ok(()) => {
            status.set(Status::Installing(release.clone()));
            // let the notice show before the window goes
            crate::sleep(Duration::from_millis(500)).await;
            quit();
        }
        Err(error) => status.set(failed(error)),
    }
}

async fn download_and_start(release: &Release, mut status: Signal<Status>) -> Result<(), String> {
    if !RELEASE {
        return Err("development builds do not install updates".into());
    }

    let install = install_kind();
    let (file, sums) = wanted_files(&install).ok_or("this copy cannot update itself")?;
    let asset = release
        .asset(&file)
        .ok_or_else(|| format!("the release has no {file}"))?;
    let sums = release
        .asset(sums)
        .ok_or_else(|| format!("the release has no {sums}"))?;
    let client = client()?;

    let sums = client
        .get(&sums.browser_download_url)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("could not download the checksum: {error}"))?
        .text()
        .await
        .map_err(|error| format!("could not download the checksum: {error}"))?;
    let expected = expected_hash(&sums, &file)
        .ok_or_else(|| format!("the checksum file does not list {file}"))?;

    // beside the AppImage, so the final rename stays on one file system
    let target = match &install {
        Install::AppImage(path) => path.with_file_name(format!(".{file}.update")),
        _ => {
            let folder = std::env::temp_dir().join("accordance-update");
            std::fs::create_dir_all(&folder)
                .map_err(|error| format!("could not make a download folder: {error}"))?;
            folder.join(format!("accordance-{}-setup.exe", release.version))
        }
    };

    let mut response = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("could not download {file}: {error}"))?;
    let total = response.content_length().unwrap_or(asset.size);
    let mut output = std::fs::File::create(&target)
        .map_err(|error| format!("could not write {}: {error}", target.display()))?;
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    let mut last_shown = 0u64;

    status.set(Status::Downloading {
        release: release.clone(),
        done,
        total,
    });

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("the download of {file} stopped: {error}"))?
    {
        hasher.update(&chunk);
        output
            .write_all(&chunk)
            .map_err(|error| format!("could not write {}: {error}", target.display()))?;
        done += chunk.len() as u64;

        // about every 1%
        if done - last_shown > total / 100 {
            last_shown = done;
            status.set(Status::Downloading {
                release: release.clone(),
                done,
                total,
            });
        }
    }

    output
        .sync_all()
        .map_err(|error| format!("could not write {}: {error}", target.display()))?;
    drop(output);

    let actual = hex(&hasher.finalize());

    if actual != expected {
        let _ = std::fs::remove_file(&target);
        return Err(format!(
            "the download does not match the release's checksum (expected {expected}, got {actual})"
        ));
    }

    start(&install, &target)
}

/// starts the checked download
fn start(install: &Install, download: &std::path::Path) -> Result<(), String> {
    match install {
        #[cfg(windows)]
        Install::WindowsInstaller => {
            use std::os::windows::process::CommandExt;
            /// no console window for the installer's process
            const DETACHED_PROCESS: u32 = 0x0000_0008;

            std::process::Command::new(download)
                .args(["/S", "/RELAUNCH"])
                .creation_flags(DETACHED_PROCESS)
                .spawn()
                .map_err(|error| format!("could not start the installer: {error}"))?;
            Ok(())
        }
        #[cfg(target_os = "linux")]
        Install::AppImage(path) => {
            use std::os::unix::fs::PermissionsExt;

            std::fs::set_permissions(download, std::fs::Permissions::from_mode(0o755))
                .map_err(|error| format!("could not make the new AppImage runnable: {error}"))?;
            std::fs::rename(download, path)
                .map_err(|error| format!("could not replace {}: {error}", path.display()))?;
            std::process::Command::new(path)
                .spawn()
                .map_err(|error| format!("could not start the new AppImage: {error}"))?;
            Ok(())
        }
        _ => {
            let _ = download;
            Err("this copy cannot update itself".into())
        }
    }
}

/// quits the app the way the tray's Quit does
fn quit() {
    #[cfg(feature = "native")]
    blitz_shell::send_tray_command(blitz_shell::TrayCommand::Quit);
    #[cfg(not(feature = "native"))]
    std::process::exit(0);
}

/// opens a page in the browser (only the project's own release pages)
pub fn open_page(url: &str) {
    if !url.starts_with(crate::version::RELEASES_URL) {
        return;
    }

    #[cfg(windows)]
    let result = std::process::Command::new("explorer.exe").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(url).spawn();

    if let Err(error) = result {
        eprintln!("could not open the release page: {error}");
    }
}

/// the workspace's notice of a new release, its download and a failed install.
/// `in_call`: installing restarts the app, so it asks first
#[component]
pub fn UpdateNotice(in_call: bool) -> Element {
    let mut preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let Updates(status) = use_context::<Updates>();
    let Later(mut later) = use_context::<Later>();
    let mut confirming = use_signal(|| false);
    let skipped = preferences.read().updates.skipped_version.clone();

    match status() {
        Status::Available(release)
            if skipped.as_deref() != Some(&release.version.to_string())
                && later.read().as_ref() != Some(&release.version) =>
        {
            let version = release.version.clone();
            let installable = release.installable();

            rsx! {
                div { class: "banner update", role: "status",
                    if confirming() {
                        span { "Updating restarts Accordance and ends your call." }
                    } else {
                        span { "Accordance {version} is available." }
                    }
                    div { class: "banner-actions",
                        if installable {
                            button {
                                class: "primary",
                                onclick: {
                                    let release = release.clone();
                                    move |_| {
                                        if in_call && !confirming() {
                                            confirming.set(true);
                                        } else {
                                            confirming.set(false);
                                            spawn(install(release.clone(), status));
                                        }
                                    }
                                },
                                "Update now"
                            }
                        }
                        if confirming() {
                            button { onclick: move |_| confirming.set(false), "Cancel" }
                        } else {
                            button {
                                onclick: {
                                    let page = release.page.clone();
                                    move |_| open_page(&page)
                                },
                                if installable { "Release notes" } else { "Download" }
                            }
                            button {
                                onclick: {
                                    let version = version.clone();
                                    move |_| later.set(Some(version.clone()))
                                },
                                "Later"
                            }
                            button {
                                onclick: {
                                    let version = version.to_string();
                                    move |_| {
                                        let mut current = preferences.write();
                                        current.updates.skipped_version = Some(version.clone());
                                        current.save();
                                    }
                                },
                                "Skip this version"
                            }
                        }
                    }
                }
            }
        }
        Status::Downloading {
            release,
            done,
            total,
        } => rsx! {
            div { class: "banner update", role: "status",
                span {
                    "Downloading Accordance {release.version}: {done * 100 / total.max(1)}%"
                }
            }
        },
        Status::Installing(release) => rsx! {
            div { class: "banner update", role: "status",
                span { "Starting Accordance {release.version}…" }
            }
        },
        Status::InstallFailed(release, error)
            if later.read().as_ref() != Some(&release.version) =>
        {
            let version = release.version.clone();

            rsx! {
                div { class: "banner error", role: "alert",
                    span { "Could not install Accordance {version}: {error}" }
                    div { class: "banner-actions",
                        button {
                            onclick: {
                                let release = release.clone();
                                move |_| { spawn(install(release.clone(), status)); }
                            },
                            "Try again"
                        }
                        button {
                            onclick: {
                                let page = release.page.clone();
                                move |_| open_page(&page)
                            },
                            "Download"
                        }
                        button {
                            onclick: move |_| later.set(Some(version.clone())),
                            "Later"
                        }
                    }
                }
            }
        }
        _ => rsx! {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, prerelease: bool, draft: bool) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.into(),
            html_url: format!("{}/tag/{tag}", crate::version::RELEASES_URL),
            prerelease,
            draft,
            assets: Vec::new(),
        }
    }

    #[test]
    fn picks_the_newest_newer_release() {
        let current = Version::new(0, 1, 2);
        let list = || {
            vec![
                release("v0.1.1", true, false),
                release("v0.1.4", true, false),
                release("v0.1.3", false, false),
                release("v0.2.0", false, true),
                release("nightly", true, false),
            ]
        };

        let newest = pick_newest(list(), &current, true).unwrap();
        assert_eq!(newest.version, Version::new(0, 1, 4));
        assert!(newest.prerelease);

        // drafts never, pre-releases only when asked for
        let stable = pick_newest(list(), &current, false).unwrap();
        assert_eq!(stable.version, Version::new(0, 1, 3));

        assert_eq!(pick_newest(list(), &Version::new(0, 1, 4), true), None);
    }

    #[test]
    fn reads_checksum_files() {
        let hash = "a".repeat(64);
        let sums = format!(
            "{hash}  accordance-linux-x64.AppImage\n{}  accordance-linux-arm64.AppImage\n",
            "b".repeat(64)
        );

        assert_eq!(
            expected_hash(&sums, "accordance-linux-x64.AppImage"),
            Some(hash.clone())
        );
        assert_eq!(
            expected_hash(&format!("{hash} *setup.exe"), "setup.exe"),
            Some(hash)
        );
        assert_eq!(expected_hash(&sums, "other"), None);
        assert_eq!(expected_hash("short  setup.exe", "setup.exe"), None);
    }

    /// asks the real GitHub: the newest release after 0.1.0 carries every file the
    /// updater downloads, and its checksum files name them
    #[tokio::test]
    #[ignore = "needs the network"]
    async fn real_releases_have_the_updater_files() {
        let releases: Vec<GitHubRelease> = client()
            .unwrap()
            .get(RELEASES_API)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let newest = pick_newest(releases, &Version::new(0, 1, 0), true).expect("a release");
        println!("newest: {} {}", newest.version, newest.page);

        for install in [
            Install::WindowsInstaller,
            Install::AppImage(std::path::PathBuf::from("accordance.AppImage")),
        ] {
            let (file, sums) = wanted_files(&install).expect("downloadable");
            assert!(newest.asset(&file).is_some(), "{file} is missing");
            let sums_asset = newest
                .asset(sums)
                .unwrap_or_else(|| panic!("{sums} is missing"));
            let text = client()
                .unwrap()
                .get(&sums_asset.browser_download_url)
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap();
            let hash =
                expected_hash(&text, &file).unwrap_or_else(|| panic!("{file} not in {sums}"));
            assert_eq!(hash.len(), 64);
        }
    }

    #[test]
    fn hex_is_lowercase_pairs() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
    }
}
