//! Bundles chat fonts and embeds Windows icon and version resources.

use base64::{Engine, engine::general_purpose::STANDARD};
use std::{env, fmt::Write, fs, path::PathBuf, process::Command};

#[path = "../../tools/product-notices.rs"]
mod product_notices;

fn main() {
    println!("cargo:rerun-if-changed=../../tools/product-notices.rs");
    println!("cargo:rerun-if-changed=../../licenses/rust.txt");
    println!("cargo:rustc-check-cfg=cfg(accordance_nvcodec)");
    println!("cargo:rerun-if-env-changed=ACCORDANCE_NVCODEC_DIR");
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if os == "linux" && env::var_os("ACCORDANCE_NVCODEC_DIR").is_some() {
        println!("cargo:rustc-cfg=accordance_nvcodec");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icons/accordance.ico");
    bundle_chat_fonts();
    println!("cargo:rerun-if-changed=assets/icons/steam.png");
    let icon = fs::read("assets/icons/steam.png").expect("read Steam icon");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let notices = match os.as_str() {
        "linux" | "windows" => product_notices::select(&os),
        _ if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") => {
            product_notices::select("web")
        }
        _ => include_str!("../../licenses/rust.txt").to_owned(),
    };
    fs::write(out.join("rust.txt"), notices).expect("embed dependency notices");
    fs::write(
        out.join("steam-icon.txt"),
        format!("data:image/png;base64,{}", STANDARD.encode(icon)),
    )
    .expect("embed Steam icon");
    let version = stamp_version();

    // other systems, and building for Windows from them, go without
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
        || !cfg!(windows)
    {
        return;
    }
    let Some(compiler) = resource_compiler() else {
        println!("cargo:warning=rc.exe was not found, so the program has no icon");
        return;
    };

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let icon = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .join("assets/icons/accordance.ico");
    let icon = icon.display().to_string().replace('\\', "/");
    // Windows wants four numbers: the release's, without a pre-release suffix
    let mut parts = version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|part| part.parse::<u16>().unwrap_or(0));
    let mut part = || parts.next().unwrap_or(0);
    let numbers = format!("{},{},{},0", part(), part(), part());
    let script = out.join("accordance.rc");
    let resource = out.join("accordance.res");

    fs::write(
        &script,
        format!(
            r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Accordance"
      VALUE "FileDescription", "Accordance"
      VALUE "FileVersion", "{version}"
      VALUE "OriginalFilename", "accordance.exe"
      VALUE "ProductName", "Accordance"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
        ),
    )
    .expect("write the resource script");

    let status = Command::new(compiler)
        .arg("/nologo")
        .arg("/fo")
        .arg(&resource)
        .arg(&script)
        .status()
        .expect("run rc.exe");
    assert!(status.success(), "rc.exe failed");
    println!("cargo:rustc-link-arg-bins={}", resource.display());
}

/// The version the app reports, for the About page and update checks:
/// `ACCORDANCE_VERSION` (the release tag, with or without its `v`; set by the release
/// workflows) or the package's own. `ACCORDANCE_APP_RELEASE` says which: only release
/// builds look for updates. `ACCORDANCE_COMMIT` is the commit they were built from.
fn stamp_version() -> String {
    println!("cargo:rerun-if-env-changed=ACCORDANCE_VERSION");
    println!("cargo:rerun-if-env-changed=ACCORDANCE_COMMIT");

    let tagged = env::var("ACCORDANCE_VERSION")
        .ok()
        .map(|tag| tag.trim().trim_start_matches('v').to_owned())
        .filter(|version| !version.is_empty());
    let version = tagged
        .clone()
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION"));
    let commit: String = env::var("ACCORDANCE_COMMIT")
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(12)
        .collect();

    println!("cargo:rustc-env=ACCORDANCE_APP_VERSION={version}");
    println!(
        "cargo:rustc-env=ACCORDANCE_APP_RELEASE={}",
        if tagged.is_some() { "1" } else { "" }
    );
    println!("cargo:rustc-env=ACCORDANCE_APP_COMMIT={commit}");
    version
}

/// Embed fonts for plain Cargo builds and packaged clients alike.
fn bundle_chat_fonts() {
    let mut css = String::new();
    for (family, file, weights, license) in [
        ("Inter", "Inter.ttf", "100 900", "inter-OFL.txt"),
        (
            "Atkinson Hyperlegible Next",
            "AtkinsonHyperlegibleNext.ttf",
            "200 800",
            "atkinsonhyperlegiblenext-OFL.txt",
        ),
        (
            "Source Sans 3",
            "SourceSans3.ttf",
            "200 900",
            "sourcesans3-OFL.txt",
        ),
    ] {
        let license_path = format!("assets/fonts/{license}");
        println!("cargo:rerun-if-changed={license_path}");
        let notice = fs::read_to_string(&license_path)
            .unwrap_or_else(|error| panic!("{license_path}: {error}"));
        writeln!(css, "/* {notice} */").expect("embed the font license");
        let path = format!("assets/fonts/{file}");
        println!("cargo:rerun-if-changed={path}");
        let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        let data = STANDARD.encode(bytes);
        writeln!(
            css,
            "@font-face {{ font-family: '{family}'; font-weight: {weights}; font-display: swap; src: url(data:font/ttf;base64,{data}) format('truetype'); }}",
        )
        .expect("build font stylesheet");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out.join("chat-fonts.css"), css).expect("write chat font stylesheet");
}

/// the newest installed SDK's `rc.exe`
fn resource_compiler() -> Option<PathBuf> {
    let kits = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    let host = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let mut found: Vec<_> = fs::read_dir(kits)
        .ok()?
        .flatten()
        .map(|entry| entry.path().join(host).join("rc.exe"))
        .filter(|path| path.is_file())
        .collect();
    found.sort();
    found.pop()
}
