//! A text channel's timeline and composer, with history and live messages from the
//! existing backend; also a voice channel's chat. Laid out as the Archsage Sapphire
//! design (`docs/design/archsage-sapphire.png`): oldest first, composer at the bottom.

use crate::{
    Connection,
    icons::{Icon, Svg},
    voice::{hue, initials},
};
use accordance_api::types::{Message, MessageCursor};
use dioxus::{html::FileData, prelude::*};
use std::collections::BTreeMap;

const MAX_MESSAGES: usize = 500;
const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;

#[component]
pub fn Chat(connection: Connection, channel_id: i64, channel_name: String) -> Element {
    let mut messages = use_signal(BTreeMap::<(i64, i64), Message>::new);
    let mut cursor = use_signal(|| None::<MessageCursor>);
    let history_busy = use_signal(|| true);
    let history_error = use_signal(|| None::<String>);
    let mut live_error = use_signal(|| None::<String>);
    let mut send_error = use_signal(|| None::<String>);
    let mut draft = use_signal(String::new);
    let mut file = use_signal(|| None::<FileData>);
    let mut file_picker_version = use_signal(|| 0_u64);
    let mut sending = use_signal(|| false);

    let session = connection.session.clone();
    let load_history = move |before| {
        let mut history_busy = history_busy;
        let mut history_error = history_error;
        history_busy.set(true);
        history_error.set(None);
        let session = session.clone();
        async move {
            match session.messages(channel_id, before).await {
                Ok(page) => {
                    cursor.set(page.next_cursor);
                    let mut history = messages.write();
                    for message in page.messages {
                        insert_message(&mut history, message);
                    }
                }
                Err(error) => history_error.set(Some(error.to_string())),
            }
            history_busy.set(false);
        }
    };

    let initial_history = load_history.clone();
    let session = connection.session.clone();
    use_future(move || {
        let session = session.clone();
        let initial_history = initial_history.clone();
        async move {
            let Ok(mut events) = session.on_new_message() else {
                live_error.set(Some("Could not subscribe to live messages.".into()));
                initial_history(None).await;
                return;
            };
            let started = events.wait_started().await;
            initial_history(None).await;
            if !started {
                live_error.set(Some("Could not subscribe to live messages.".into()));
                return;
            }

            while let Some(event) = events.next_as::<Message>().await {
                match event {
                    Ok(message)
                        if message.channel_id == channel_id
                            && message.parent_message_id.is_none() =>
                    {
                        insert_message(&mut messages.write(), message);
                    }
                    Ok(_) => {}
                    Err(_) => live_error.set(Some("A live message could not be read.".into())),
                }
            }
            live_error.set(Some("Live messaging disconnected.".into()));
        }
    });

    let session = connection.session.clone();
    // a click or Enter rather than the form's submit event, which Blitz does not deliver
    let mut submit = move || {
        let text = draft().trim().to_owned();
        let attachment = file();
        if sending() || (text.is_empty() && attachment.is_none()) {
            return;
        }

        sending.set(true);
        send_error.set(None);
        let session = session.clone();
        spawn(async move {
            let result = async {
                let mut uploaded = Vec::new();
                if let Some(file) = attachment {
                    if file.size() > MAX_ATTACHMENT_BYTES {
                        return Err("Choose an attachment up to 10 MiB.".to_string());
                    }
                    let bytes = file
                        .read_bytes()
                        .await
                        .map_err(|_| "Could not read the attachment.".to_string())?;
                    if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
                        return Err("Choose an attachment up to 10 MiB.".to_string());
                    }
                    uploaded.push(
                        session
                            .upload_message_file(&file.name(), bytes.to_vec())
                            .await
                            .map_err(|error| error.to_string())?,
                    );
                }
                let content = format!(
                    "<p>{}</p>",
                    html_escape::encode_text(&text).replace('\n', "<br>")
                );
                session
                    .send_message(channel_id, &content, &uploaded)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(())
            }
            .await;
            match result {
                Ok(()) => {
                    draft.set(String::new());
                    file.set(None);
                    file_picker_version += 1;
                }
                Err(message) => send_error.set(Some(message)),
            }
            sending.set(false);
        });
    };

    let attachment_name = file.read().as_ref().map(|file| file.name());

    rsx! {
        div { class: "chat",
            section { class: "timeline", aria_label: "Messages",
                if (cursor().is_some() && messages.read().len() < MAX_MESSAGES) || history_error().is_some() {
                    button {
                        class: "quiet",
                        disabled: history_busy(),
                        onclick: move |_| { spawn(load_history(cursor())); },
                        if history_error().is_some() { "Retry history" } else { "Load earlier messages" }
                    }
                }
                if history_busy() {
                    p { class: "secondary", role: "status", "Loading messages…" }
                }
                if let Some(message) = history_error() {
                    p { class: "error", role: "alert", "{message}" }
                }
                if let Some(message) = live_error() {
                    p { class: "error", role: "status", "{message}" }
                }
                if messages.read().is_empty() && !history_busy() && history_error().is_none() {
                    p { class: "secondary", "No messages yet." }
                }
                for message in messages.read().values() {
                    {
                        let author = connection
                            .server
                            .user_name(message.user_id)
                            .unwrap_or("Unknown user")
                            .to_owned();
                        rsx! {
                            article { key: "{message.id}", class: "message",
                                span {
                                    class: "avatar",
                                    style: "--hue: {hue(message.user_id)}",
                                    aria_hidden: "true",
                                    "{initials(&author)}"
                                }
                                div { class: "message-body",
                                    strong { "{author}" }
                                    p { "{plain_text(&message.content)}" }
                                    for attachment in &message.files {
                                        a {
                                            key: "{attachment.name}",
                                            class: "file-card",
                                            href: connection.session.message_file_url(attachment),
                                            target: "_blank",
                                            rel: "noopener noreferrer",
                                            Svg { icon: Icon::Paperclip, size: 22 }
                                            span { "{attachment.original_name}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "composer", role: "form",
                label { class: "attach", title: "Attach a file (up to 10 MiB)",
                    Svg { icon: Icon::Paperclip }
                    span { class: "visually-hidden", "Attach a file" }
                    input {
                        key: "{file_picker_version}",
                        r#type: "file",
                        disabled: sending(),
                        onchange: move |event| file.set(event.files().into_iter().next()),
                    }
                }
                div { class: "composer-input",
                    if let Some(name) = attachment_name {
                        span { class: "chip",
                            "{name}"
                            button {
                                r#type: "button",
                                class: "icon-button",
                                aria_label: "Remove attachment",
                                onclick: move |_| {
                                    file.set(None);
                                    file_picker_version += 1;
                                },
                                Svg { icon: Icon::Close, size: 14 }
                            }
                        }
                    }
                    textarea {
                        onkeydown: {
                            let mut submit = submit.clone();
                            move |event: KeyboardEvent| {
                                // Enter sends and Shift+Enter starts a new line, as in the
                                // React client
                                if event.key() == Key::Enter && !event.modifiers().shift() {
                                    event.prevent_default();
                                    submit();
                                }
                            }
                        },
                        aria_label: "Message #{channel_name}",
                        placeholder: "Message #{channel_name}",
                        rows: "1",
                        disabled: sending(),
                        value: "{draft}",
                        oninput: move |event| draft.set(event.value()),
                    }
                }
                button {
                    r#type: "button",
                    class: "primary",
                    onclick: move |_| submit(),
                    disabled: sending() || (draft.read().trim().is_empty() && file.read().is_none()),
                    if sending() { "Sending…" } else { "Send" }
                }
            }
            if let Some(message) = send_error() {
                p { class: "error composer-error", role: "alert", "{message}" }
            }
        }
    }
}

fn insert_message(history: &mut BTreeMap<(i64, i64), Message>, message: Message) {
    history.insert((message.created_at, message.id), message);
    if history.len() > MAX_MESSAGES {
        history.pop_first();
    }
}

// Render server HTML as escaped Dioxus text during the first compatibility slice.
fn plain_text(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some((before, tag)) = rest.split_once('<') {
        text.push_str(before);
        let Some((tag, after)) = tag.split_once('>') else {
            text.push('<');
            text.push_str(tag);
            return html_escape::decode_html_entities(&text).into_owned();
        };
        if matches!(tag, "/p" | "/div" | "br" | "br/" | "br /") {
            text.push('\n');
        }
        rest = after;
    }
    text.push_str(rest);
    html_escape::decode_html_entities(text.trim_end()).into_owned()
}
