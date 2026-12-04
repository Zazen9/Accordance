//! This build's version, set by `build.rs`: the release tag for release builds, else the
//! package version.

/// for example `0.1.5`
pub const VERSION: &str = env!("ACCORDANCE_APP_VERSION");

/// whether a release workflow built this from a version tag; only those check for updates
pub const RELEASE: bool = !env!("ACCORDANCE_APP_RELEASE").is_empty();

/// the commit it was built from, shortened; empty outside the release workflows
pub const COMMIT: &str = env!("ACCORDANCE_APP_COMMIT");

/// where releases are published
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub const RELEASES_URL: &str = "https://github.com/Zazen9/Accordance/releases";

/// what this copy is, for the About page
pub fn build_description() -> &'static str {
    if cfg!(target_arch = "wasm32") {
        "Web app, updated with your server"
    } else if RELEASE {
        "Release build"
    } else {
        "Development build"
    }
}
