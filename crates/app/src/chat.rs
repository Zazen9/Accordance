//! A text channel's timeline and composer, with history and live messages from the
//! existing backend; also a voice channel's chat. Laid out as the Archsage Sapphire
//! design (`docs/design/archsage-sapphire.png`): oldest first, composer at the bottom.

use crate::{
    Connection,
    file_picker::{ANY_FILE, FilePicker, PickedFile},
    icons::{Icon, Svg},
    local_time::LocalTime,
    sleep,
};
use accordance_api::types::{DELETED_USER_NAME, Message, MessageCursor, PublicUser, UserDeleted};
use dioxus::prelude::*;
use std::{collections::BTreeMap, time::Duration};

const MAX_MESSAGES: usize = 500;
const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
/// how often to check whether the day has changed
const DAY_CHECK: Duration = Duration::from_secs(30);

#[component]
pub fn Chat(
    connection: Connection,
    channel_id: i64,
    channel_name: String,
    members: ReadSignal<BTreeMap<i64, PublicUser>>,
    #[props(default)] direct_message: bool,
    #[props(default = true)] allow_attachments: bool,
) -> Element {
    let mut messages = use_signal(BTreeMap::<(i64, i64), Message>::new);
    let mut cursor = use_signal(|| None::<MessageCursor>);
    let history_busy = use_signal(|| true);
    let history_error = use_signal(|| None::<String>);
    let mut live_error = use_signal(|| None::<String>);
    let mut send_error = use_signal(|| None::<String>);
    let mut draft = use_signal(String::new);
    let mut file = use_signal(|| None::<PickedFile>);
    let mut sending = use_signal(|| false);

    // "Today" becomes "Yesterday" at midnight while the chat stays open
    let mut today = use_signal(|| LocalTime::now().day);
    use_future(move || async move {
        loop {
            sleep(DAY_CHECK).await;
            let now = LocalTime::now().day;
            if now != *today.peek() {
                today.set(now);
            }
        }
    });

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
    use_future(move || {
        let session = session.clone();
        async move {
            let Ok(mut events) = session.on_member_deleted() else {
                return;
            };
            while let Some(event) = events.next_as::<UserDeleted>().await {
                if let Ok(event) = event
                    && event.is_wipe
                {
                    messages
                        .write()
                        .retain(|_, message| message.user_id != event.user_id);
                }
            }
        }
    });

    let session = connection.session.clone();
    // a click or Enter rather than the form's submit event, which Blitz does not deliver
    let mut submit = move || {
        let text = draft().trim().to_owned();
        let attachment = allow_attachments.then(&*file).flatten();
        if sending() || (text.is_empty() && attachment.is_none()) {
            return;
        }

        sending.set(true);
        send_error.set(None);
        let session = session.clone();
        spawn(async move {
            let result = async {
                let mut uploaded = Vec::new();
                // the picker read and size checked it when it was chosen
                if let Some(file) = attachment {
                    uploaded.push(
                        session
                            .upload_message_file(&file.name, file.bytes)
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
                }
                Err(message) => send_error.set(Some(message)),
            }
            sending.set(false);
        });
    };

    let attachment_name = file
        .read()
        .as_ref()
        .filter(|_| allow_attachments)
        .map(|file| file.name.clone());
    let composer_label = if direct_message {
        format!("Message {channel_name}")
    } else {
        format!("Message #{channel_name}")
    };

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
                for (message, sent, new_day) in with_days(messages.read().values()) {
                    {
                        let member = members.read().get(&message.user_id).cloned();
                        let author = member.as_ref()
                            .map_or("Unknown user", |member| {
                                if member.name == DELETED_USER_NAME { "Deleted user" } else { &member.name }
                            })
                            .to_owned();
                        let photo = member
                            .and_then(|member| member.avatar)
                            .map(|file| connection.session.message_file_url(&file));
                        rsx! {
                            Fragment { key: "{message.id}",
                                if new_day {
                                    div { class: "day-rule", role: "separator",
                                        span { class: "day-line" }
                                        span { "{sent.day.label(today())}" }
                                        span { class: "day-line" }
                                    }
                                }
                                article { class: "message",
                                    crate::voice::Avatar {
                                        user_id: message.user_id,
                                        name: author.clone(),
                                        url: photo,
                                        size: "",
                                    }
                                    div { class: "message-body",
                                        div { class: "message-head",
                                            strong { "{author}" }
                                            time { "{sent.label(today())}" }
                                        }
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
            }
            div { class: "composer", role: "form",
                if allow_attachments {
                  FilePicker {
                    class: "attach",
                    title: "Attach a file (up to 10 MiB)",
                    kind: ANY_FILE,
                    max_bytes: MAX_ATTACHMENT_BYTES,
                    disabled: sending(),
                    on_pick: move |picked: Result<PickedFile, String>| match picked {
                        Ok(picked) => {
                            send_error.set(None);
                            file.set(Some(picked));
                        }
                        Err(message) => send_error.set(Some(message)),
                    },
                    Svg { icon: Icon::Paperclip }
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
                                onclick: move |_| file.set(None),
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
                        aria_label: "{composer_label}",
                        placeholder: "{composer_label}",
                        rows: "1",
                        // not `false`: Blitz treats a "disabled" attribute of any value as disabled
                        disabled: sending().then_some(true),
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

/// Each message with its local time, and whether its day differs from the message before.
fn with_days<'a>(
    messages: impl Iterator<Item = &'a Message>,
) -> Vec<(&'a Message, LocalTime, bool)> {
    let mut previous = None;
    messages
        .map(|message| {
            let sent = LocalTime::from_millis(message.created_at);
            let new_day = previous
                .replace(sent.day)
                .is_some_and(|day| day != sent.day);
            (message, sent, new_day)
        })
        .collect()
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
