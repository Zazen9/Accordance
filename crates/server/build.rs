//! embeds the Drizzle migrations (`migrations/`) in journal order, so the binary carries
//! them and applies them the way Drizzle does (`src/db/migrate.rs`), and stamps the
//! version the server reports

use std::{env, fmt::Write, fs, path::Path};

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").unwrap();
    let dir = Path::new(&manifest).join("migrations");
    let journal_path = dir.join("meta").join("_journal.json");

    println!("cargo::rerun-if-changed={}", dir.display());
    stamp_version();

    let journal: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&journal_path).unwrap()).unwrap();
    let mut out = String::from("&[\n");

    for entry in journal["entries"].as_array().unwrap() {
        let tag = entry["tag"].as_str().unwrap();
        let when = entry["when"].as_u64().unwrap();
        let file = dir.join(format!("{tag}.sql"));

        assert!(file.exists(), "missing migration {}", file.display());
        println!("cargo::rerun-if-changed={}", file.display());

        writeln!(
            out,
            "    Migration {{ tag: {tag:?}, when: {when}, sql: include_str!({:?}) }},",
            file.display().to_string()
        )
        .unwrap();
    }

    out.push(']');
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("migrations.rs"),
        out,
    )
    .unwrap();
}

/// `ACCORDANCE_VERSION` (the release tag, with or without its `v`; set by the Docker
/// workflow on a tag) or the package's own, as `ACCORDANCE_SERVER_VERSION`
fn stamp_version() {
    println!("cargo::rerun-if-env-changed=ACCORDANCE_VERSION");
    let version = env::var("ACCORDANCE_VERSION")
        .ok()
        .map(|tag| tag.trim().trim_start_matches('v').to_owned())
        .filter(|version| !version.is_empty())
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo::rustc-env=ACCORDANCE_SERVER_VERSION={version}");
}
