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

fn too_large(max_bytes: u64) -> String {
    format!("Choose a file up to {} MiB.", max_bytes / (1024 * 1024))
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
    #[cfg(feature = "native")]
    {
        let pick = move |_| {
            if disabled {
                return;
            }

            spawn(async move {
                let mut dialog = rfd::AsyncFileDialog::new().set_title(title);

                if !kind.extensions.is_empty() {
                    dialog = dialog.add_filter(kind.label, kind.extensions);
                }

                // dismissing the dialog is not an error
                let Some(handle) = dialog.pick_file().await else {
                    return;
                };
                let name = handle.file_name();
                let path = existing_path(handle.path());

                // read here rather than with `FileHandle::read`, which unwraps I/O errors
                // and takes the whole app down when the portal's path cannot be opened
                let read = tokio::task::spawn_blocking(move || {
                    let size = std::fs::metadata(&path)?.len();

                    if size > max_bytes {
                        return Ok(None);
                    }

                    std::fs::read(&path).map(Some)
                })
                .await;

                match read {
                    Ok(Ok(Some(bytes))) => on_pick.call(Ok(PickedFile { name, bytes })),
                    Ok(Ok(None)) => on_pick.call(Err(too_large(max_bytes))),
                    Ok(Err(error)) => on_pick.call(Err(format!(
                        "Could not read {}: {error}",
                        handle.path().display()
                    ))),
                    Err(_) => on_pick.call(Err("Could not read the file.".into())),
                }
            });
        };

        rsx! {
            button {
                r#type: "button",
                class,
                title,
                aria_label: title,
                disabled,
                onclick: pick,
                {children}
            }
        }
    }

    #[cfg(not(feature = "native"))]
    {
        // a new input after each pick, so choosing the same file again still fires
        let mut version = use_signal(|| 0_u64);

        rsx! {
            label { class, title,
                {children}
                span { class: "visually-hidden", "{title}" }
                input {
                    key: "{version}",
                    r#type: "file",
                    accept: kind.mime_types,
                    disabled,
                    onchange: move |event| {
                        let Some(file) = event.files().into_iter().next() else {
                            return;
                        };

                        version += 1;

                        if file.size() > max_bytes {
                            on_pick.call(Err(too_large(max_bytes)));
                            return;
                        }

                        spawn(async move {
                            match file.read_bytes().await {
                                Ok(bytes) => on_pick.call(Ok(PickedFile {
                                    name: file.name(),
                                    bytes: bytes.to_vec(),
                                })),
                                Err(_) => on_pick.call(Err("Could not read the file.".into())),
                            }
                        });
                    },
                }
            }
        }
    }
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
