//! Choosing a file to upload (a chat attachment, a server emblem). The browser and the
//! WebView desktop build use `<input type="file">`. Blitz, the native desktop renderer,
//! opens a dialog for that input but never hands the file to the app (dioxus-native
//! 0.7.10's `files()` is always empty and no change event is sent), so there the picker
//! is a button that opens the system dialog through `rfd` (the xdg portal on Linux).
//! Either way the file is read when it is chosen and size checked before reading.

use dioxus::prelude::*;

/// a chosen file, read into memory
#[derive(Clone, PartialEq)]
pub struct PickedFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// which files to offer: MIME types for the browser's `accept` and extensions for the
/// native dialog's filter; empty for any file
#[derive(Clone, Copy, PartialEq)]
pub struct FileKind {
    pub label: &'static str,
    pub mime_types: &'static str,
    pub extensions: &'static [&'static str],
}

pub const ANY_FILE: FileKind = FileKind {
    label: "All files",
    mime_types: "",
    extensions: &[],
};

pub const IMAGE: FileKind = FileKind {
    label: "Images",
    mime_types: "image/png,image/jpeg,image/webp,image/gif,image/svg+xml",
    extensions: &["png", "jpg", "jpeg", "webp", "gif", "svg"],
};

/// the portal's path when it is a readable file, else the first variant that is: without
/// trailing slashes (KDE maps virtual locations such as `trash:/` through kio-fuse to a
/// path ending in "/"), then percent-decoded (a `file://` URI passed on undecoded turns
/// "my file.txt" into "my%20file.txt")
#[cfg(feature = "native")]
fn existing_path(path: &std::path::Path) -> std::path::PathBuf {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim_start_matches("file://").trim_end_matches('/');
    let candidates = [raw.to_string(), trimmed.to_owned(), percent_decode(trimmed)];

    candidates
        .iter()
        .map(std::path::PathBuf::from)
        .find(|candidate| candidate.is_file())
        .or_else(|| kio_trash_target(std::path::Path::new(trimmed)))
        .unwrap_or_else(|| path.to_owned())
}

/// KDE's Trash through kio-fuse: each entry is a link to another kio-fuse path that does
/// not resolve, of the form `<mount>/trash/<real absolute path>`; the real file is that
/// absolute path, in the user's Trash folder
#[cfg(feature = "native")]
fn kio_trash_target(link: &std::path::Path) -> Option<std::path::PathBuf> {
    let target = std::fs::read_link(link).ok()?;
    let target = target.to_string_lossy();

    if !target.contains("/kio-fuse-") {
        return None;
    }

    let (_, real) = target.split_once("/trash/")?;
    let real = std::path::PathBuf::from(format!("/{real}"));

    real.is_file().then_some(real)
}

/// `%XX` escapes to bytes; anything malformed is kept as written
#[cfg(any(feature = "native", test))]
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        let escape = bytes
            .get(index + 1..index + 3)
            .filter(|_| bytes[index] == b'%')
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());

        match escape {
            Some(byte) => {
                out.push(byte);
                index += 3;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn too_large(max_bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if max_bytes.is_multiple_of(MIB) {
        format!("Choose a file up to {} MiB.", max_bytes / MIB)
    } else {
        format!("Choose a file up to {max_bytes} bytes.")
    }
}

/// a control that picks one file; `children` are what it shows (an icon, a label)
#[component]
pub fn FilePicker(
    class: &'static str,
    title: &'static str,
    kind: FileKind,
    max_bytes: u64,
    disabled: bool,
    on_pick: EventHandler<Result<PickedFile, String>>,
    children: Element,
) -> Element {
    rsx! {
        FilesPicker {
            class, title, kind, max_bytes, disabled,
            max_files: 1,
            on_pick: move |result: Result<Vec<PickedFile>, String>| {
                on_pick.call(result.map(|mut files| files.remove(0)));
            },
            {children}
        }
    }
}

/// Reads at most 20 MiB across a selection. A failed read leaves the selection unsubmitted.
#[component]
pub fn FilesPicker(
    class: &'static str,
    title: &'static str,
    kind: FileKind,
    max_bytes: u64,
    max_files: usize,
    disabled: bool,
    on_pick: EventHandler<Result<Vec<PickedFile>, String>>,
    children: Element,
) -> Element {
    let mut picking = use_signal(|| false);
    let unavailable = disabled || picking();
    let total_limit = if max_files == 1 {
        max_bytes
    } else {
        20 * 1024 * 1024
    };
    #[cfg(feature = "native")]
    {
        let pick = move |_| {
            if disabled || *picking.peek() {
                return;
            }
            picking.set(true);

            spawn(async move {
                let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
                if !kind.extensions.is_empty() {
                    dialog = dialog.add_filter(kind.label, kind.extensions);
                }
                let handles = if max_files == 1 {
                    dialog.pick_file().await.map(|file| vec![file])
                } else {
                    dialog.pick_files().await
                };
                if let Some(handles) = handles.filter(|files| !files.is_empty()) {
                    let paths: Vec<_> = handles
                        .iter()
                        .map(|file| (file.file_name(), file.path().to_owned()))
                        .collect();
                    let result = tokio::task::spawn_blocking(move || {
                        use std::io::Read;

                        check_count(paths.len(), max_files)?;
                        let mut used = 0;
                        let mut files = Vec::new();
                        for (name, path) in paths {
                            let limit = max_bytes.min(total_limit - used);
                            let mut bytes = Vec::new();
                            let read = std::fs::File::open(existing_path(&path))
                                .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes));
                            read.map_err(|error| format!("Could not read {name}: {error}"))?;
                            check_size(&name, bytes.len() as u64, used, max_bytes, total_limit)?;
                            used += bytes.len() as u64;
                            files.push(PickedFile { name, bytes });
                        }
                        Ok(files)
                    })
                    .await;
                    picking.set(false);
                    on_pick.call(
                        result.unwrap_or_else(|_| Err("Could not read the selection.".into())),
                    );
                } else {
                    picking.set(false);
                }
            });
        };

        rsx! {
            button {
                r#type: "button", class, title, aria_label: title,
                disabled: unavailable, onclick: pick,
                {children}
            }
        }
    }

    #[cfg(not(feature = "native"))]
    {
        let mut version = use_signal(|| 0_u64);
        rsx! {
            label { class, title, aria_disabled: unavailable,
                {children}
                span { class: "visually-hidden", "{title}" }
                input {
                    key: "{version}",
                    r#type: "file",
                    accept: kind.mime_types,
                    multiple: (max_files > 1).then_some(true),
                    disabled: unavailable,
                    onchange: move |event| {
                        if disabled || *picking.peek() {
                            return;
                        }
                        let files = event.files();
                        if files.is_empty() {
                            return;
                        }
                        version += 1;
                        picking.set(true);
                        spawn(async move {
                            let result = async {
                                check_count(files.len(), max_files)?;
                                let mut used = 0;
                                let mut picked = Vec::new();
                                for file in files {
                                    let name = file.name();
                                    check_size(&name, file.size(), used, max_bytes, total_limit)?;
                                    let bytes = file.read_bytes().await
                                        .map_err(|_| format!("Could not read {name}."))?;
                                    check_size(&name, bytes.len() as u64, used, max_bytes, total_limit)?;
                                    used += bytes.len() as u64;
                                    picked.push(PickedFile { name, bytes: bytes.to_vec() });
                                }
                                Ok(picked)
                            }.await;
                            picking.set(false);
                            on_pick.call(result);
                        });
                    },
                }
            }
        }
    }
}

fn check_count(count: usize, limit: usize) -> Result<(), String> {
    if count > limit {
        return Err(format!("Choose up to {limit} files at a time."));
    }
    Ok(())
}

fn check_size(
    name: &str,
    size: u64,
    used: u64,
    file_limit: u64,
    total_limit: u64,
) -> Result<(), String> {
    if size > file_limit {
        return Err(format!("{name}: {}", too_large(file_limit)));
    }
    if size > total_limit - used {
        return Err(format!(
            "Choose up to {} MiB in total.",
            total_limit / (1024 * 1024)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::percent_decode;

    #[test]
    fn decodes_percent_escapes_and_keeps_malformed_ones() {
        assert_eq!(
            percent_decode("/home/me/my%20file.txt"),
            "/home/me/my file.txt"
        );
        assert_eq!(percent_decode("/tmp/caf%C3%A9"), "/tmp/café");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}
