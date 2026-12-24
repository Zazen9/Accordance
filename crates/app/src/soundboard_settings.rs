use crate::{
    Connection,
    controls::Modal,
    file_picker::{FileKind, FilePicker, PickedFile},
};
use accordance_api::types::SoundboardItem;
use dioxus::prelude::*;

const WAV: FileKind = FileKind {
    label: "WAV audio",
    mime_types: "audio/wav,audio/x-wav,.wav",
    extensions: &["wav"],
};

#[component]
pub(crate) fn SoundboardSettings(connection: Connection) -> Element {
    let session = connection.session.clone();
    let mut items = use_resource(move || {
        let session = session.clone();
        async move { session.soundboard_items().await }
    });
    let mut replacing = use_signal(|| None::<String>);
    let mut removing = use_signal(|| None::<SoundboardItem>);
    let mut file = use_signal(|| None::<PickedFile>);
    let mut name = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let save = {
        let session = connection.session.clone();
        move |_| {
            if *busy.peek() {
                return;
            }
            let Some(audio) = file.peek().clone() else {
                return;
            };
            let label = name.peek().trim().to_owned();
            if label.is_empty() {
                return;
            }
            let id = replacing.peek().clone();
            let session = session.clone();
            busy.set(true);
            error.set(None);
            spawn(async move {
                match session
                    .save_soundboard_item(id.as_deref(), &label, &audio.bytes)
                    .await
                {
                    Ok(()) => {
                        replacing.set(None);
                        file.set(None);
                        name.set(String::new());
                        items.restart();
                    }
                    Err(failure) => error.set(Some(failure.to_string())),
                }
                busy.set(false);
            });
        }
    };

    rsx! {
        section { class: "settings-section", aria_label: "Soundboard",
            header { class: "settings-header",
                div {
                    h2 { "Soundboard" }
                    p { class: "secondary", "Add and manage audio clips for this server." }
                }
            }
            div { class: "settings-card",
                h3 { class: "card-title", if replacing().is_some() { "Replace clip" } else { "Add clip" } }
                p { class: "card-body secondary", "Choose a 16-bit PCM WAV up to 5 seconds and 1 MiB." }
                div { class: "card-body",
                    label { class: "field",
                        "Clip name"
                        input {
                            value: "{name()}",
                            maxlength: 48,
                            disabled: busy(),
                            oninput: move |event| name.set(event.value()),
                        }
                    }
                }
                div { class: "card-body settings-actions",
                    FilePicker {
                        class: "quiet file-button",
                        title: "Choose a WAV clip",
                        kind: WAV,
                        max_bytes: 1_048_576,
                        disabled: busy(),
                        on_pick: move |picked: Result<PickedFile, String>| match picked {
                            Ok(picked) => {
                                if name.peek().trim().is_empty() {
                                    name.set(picked.name.trim_end_matches(".wav").chars().take(48).collect());
                                }
                                file.set(Some(picked));
                                error.set(None);
                            }
                            Err(message) => error.set(Some(message)),
                        },
                        if let Some(file) = file.read().as_ref() { "{file.name}" } else { "Choose WAV" }
                    }
                    if replacing().is_some() {
                        button {
                            disabled: busy(),
                            onclick: move |_| {
                                replacing.set(None);
                                file.set(None);
                                name.set(String::new());
                            },
                            "Cancel"
                        }
                    }
                    button {
                        class: "primary",
                        disabled: busy() || file.read().is_none() || name.read().trim().is_empty(),
                        onclick: save,
                        if replacing().is_some() { "Replace" } else { "Add" }
                    }
                }
                if let Some(error) = error() {
                    p { class: "card-body", role: "alert", "{error}" }
                }
            }
            div { class: "settings-card",
                h3 { class: "card-title", "Clips" }
                match items.read().as_ref() {
                    None => rsx! { p { class: "card-body secondary", "Loading clips…" } },
                    Some(Err(error)) => rsx! { p { class: "card-body", role: "alert", "{error}" } },
                    Some(Ok(entries)) if entries.is_empty() => rsx! { p { class: "card-body secondary", "No clips yet." } },
                    Some(Ok(entries)) => rsx! {
                        ul { class: "settings-list",
                            for item in entries.iter() {
                                li { class: "list-row", key: "{item.id}",
                                    span { class: "list-main", "{item.name}" }
                                    button {
                                        class: "quiet",
                                        disabled: busy(),
                                        aria_label: "Replace {item.name}",
                                        onclick: {
                                            let item = item.clone();
                                            move |_| {
                                                name.set(item.name.clone());
                                                replacing.set(Some(item.id.clone()));
                                                file.set(None);
                                                error.set(None);
                                            }
                                        },
                                        "Replace"
                                    }
                                    button {
                                        class: "danger",
                                        disabled: busy(),
                                        aria_label: "Remove {item.name}",
                                        onclick: {
                                            let item = item.clone();
                                            move |_| removing.set(Some(item.clone()))
                                        },
                                        "Remove"
                                    }
                                }
                            }
                        }
                    },
                }
            }
        }
        if let Some(item) = removing() {
            Modal { title: "Remove soundboard clip", on_close: move |_| { if !*busy.peek() { removing.set(None); } },
                p { "Remove {item.name} from the server soundboard?" }
                div { class: "dialog-actions",
                    button {
                        class: "danger",
                        disabled: busy(),
                        onclick: {
                            let session = connection.session.clone();
                            let id = item.id.clone();
                            move |_| {
                                if *busy.peek() { return; }
                                busy.set(true);
                                error.set(None);
                                let session = session.clone();
                                let id = id.clone();
                                spawn(async move {
                                    match session.delete_soundboard_item(&id).await {
                                        Ok(()) => {
                                            if replacing.peek().as_deref() == Some(&id) {
                                                replacing.set(None);
                                                file.set(None);
                                                name.set(String::new());
                                            }
                                            items.restart();
                                        }
                                        Err(failure) => error.set(Some(failure.to_string())),
                                    }
                                    removing.set(None);
                                    busy.set(false);
                                });
                            }
                        },
                        "Remove clip"
                    }
                }
            }
        }
    }
}
