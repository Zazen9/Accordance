//! A text channel's timeline and composer, with history and live messages from the
//! existing backend; also a voice channel's chat. Laid out as the Archsage Sapphire
//! design (`docs/design/archsage-sapphire.png`): oldest first, composer at the bottom.

use crate::{
    Connection,
    file_picker::{ANY_FILE, FilePicker, PickedFile},
    icons::{Icon, Svg},
    local_time::LocalTime,
    mentions, sleep,
};
use accordance_api::types::{
    DELETED_USER_NAME, Message, MessageCursor, MessageDeleted, MessageFile, PublicUser, UserDeleted,
};
use dioxus::prelude::*;
use std::{collections::BTreeMap, time::Duration};

mod browse;

const MAX_MESSAGES: usize = 500;
const FALLBACK_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
/// how often to check whether the day has changed
const DAY_CHECK: Duration = Duration::from_secs(30);

struct MessageEdit {
    key: (i64, i64),
    draft: String,
    saving: bool,
    error: Option<String>,
}

#[component]
pub fn Chat(
    connection: Connection,
    channel_id: i64,
    channel_name: String,
    members: ReadSignal<BTreeMap<i64, PublicUser>>,
    #[props(default)] attachment_limit: Option<u64>,
    #[props(default)] direct_message: bool,
    #[props(default = true)] allow_attachments: bool,
) -> Element {
    let preferences = use_context::<Signal<crate::prefs::Preferences>>();
    let mut messages = use_signal(BTreeMap::<(i64, i64), Message>::new);
    let mut cursor = use_signal(|| None::<MessageCursor>);
    let history_busy = use_signal(|| true);
    let history_error = use_signal(|| None::<String>);
    let mut live_error = use_signal(|| None::<String>);
    let mut send_error = use_signal(|| None::<String>);
    let mut draft = use_signal(String::new);
    let mut file = use_signal(|| None::<PickedFile>);
    let mut sending = use_signal(|| false);
    let mut pasting = use_signal(|| false);
    let mut edit = use_signal(|| None::<MessageEdit>);
    let mut deletion = use_signal(|| None::<Deletion>);
    let mut deleting = use_signal(|| false);
    let mut delete_error = use_signal(|| None::<String>);
    let can_react = connection.server.can("REACT_TO_MESSAGES");
    let mut reaction_picker = use_signal(|| None::<i64>);
    let mut reaction_busy = use_signal(|| false);
    let mut reaction_error = use_signal(|| None::<String>);
    let selected_preview = use_signal(|| None::<String>);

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
    use_future(move || {
        let session = session.clone();
        async move {
            let Ok(mut events) = session.on_message_updated() else {
                return;
            };
            while let Some(event) = events.next_as::<Message>().await {
                if let Ok(message) = event
                    && message.channel_id == channel_id
                    && let Some(existing) =
                        messages.write().get_mut(&(message.created_at, message.id))
                {
                    *existing = message;
                }
            }
        }
    });

    let session = connection.session.clone();
    use_future(move || {
        let session = session.clone();
        async move {
            let Ok(mut events) = session.on_message_deleted() else {
                return;
            };
            while let Some(event) = events.next_as::<MessageDeleted>().await {
                if let Ok(event) = event
                    && event.channel_id == channel_id
                {
                    messages
                        .write()
                        .retain(|_, message| message.id != event.message_id);
                }
            }
        }
    });

    let max_attachment_bytes = attachment_limit.unwrap_or(FALLBACK_ATTACHMENT_BYTES);
    let stage_attachment = use_callback(move |picked: Result<PickedFile, String>| match picked {
        Ok(picked) => {
            send_error.set(None);
            file.set(Some(picked));
        }
        Err(message) => send_error.set(Some(message)),
    });

    let session = connection.session.clone();
    // a click or Enter rather than the form's submit event, which Blitz does not deliver
    let mut submit = move || {
        if sending() || pasting() {
            return;
        }
        let text = draft().trim().to_owned();
        let attachment = allow_attachments.then(&*file).flatten();
        if text.is_empty() && attachment.is_none() {
            return;
        }

        let content = {
            let members = members.peek();
            let names = if !direct_message && text.contains('@') {
                mentions::names(&members)
            } else {
                BTreeMap::new()
            };
            mentions::message_html(&text, &names)
        };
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

    let react = use_callback({
        let session = connection.session.clone();
        move |(message_id, emoji): (i64, String)| {
            if *reaction_busy.peek() {
                return;
            }
            reaction_picker.set(None);
            reaction_error.set(None);
            reaction_busy.set(true);
            let session = session.clone();
            spawn(async move {
                if let Err(error) = session.toggle_reaction(message_id, &emoji).await {
                    reaction_error.set(Some(error.to_string()));
                }
                reaction_busy.set(false);
            });
        }
    });

    use_effect(move || {
        let key = edit.read().as_ref().map(|edit| edit.key);
        if key.is_some_and(|key| !messages.read().contains_key(&key)) {
            edit.set(None);
        }
    });

    let own_user_id = connection.server.own_user_id;
    let save_edit = use_callback({
        let session = connection.session.clone();
        move |()| {
            let (key, replacement) = {
                let edit = edit.peek();
                let Some(edit) = edit.as_ref().filter(|edit| !edit.saving) else {
                    return;
                };
                (edit.key, edit.draft.trim().to_owned())
            };
            let original = {
                let messages = messages.peek();
                let Some(message) = messages.get(&key) else {
                    return;
                };
                if message.user_id != own_user_id
                    || message.editable == Some(false)
                    || replacement.is_empty()
                    || replacement == plain_text(&message.content).trim()
                {
                    return;
                }
                message.content.clone()
            };

            if let Some(edit) = edit.write().as_mut() {
                edit.saving = true;
                edit.error = None;
            }
            let session = session.clone();
            spawn(async move {
                let content = {
                    let members = members.peek();
                    let preserved = mentions::preserved_names(&original);
                    let mut names = if !direct_message && replacement.contains('@') {
                        mentions::names(&members)
                    } else {
                        BTreeMap::new()
                    };
                    names.extend(preserved.iter().map(|(name, id)| (name.as_str(), *id)));
                    mentions::message_html(&replacement, &names)
                };
                match session.edit_message(key.1, &content).await {
                    Ok(()) => {
                        // The live update may already have supplied the server's content.
                        if let Some(message) = messages.write().get_mut(&key)
                            && message.content == original
                        {
                            message.content = content;
                        }
                        if edit.peek().as_ref().is_some_and(|edit| edit.key == key) {
                            edit.set(None);
                        }
                    }
                    Err(error) => {
                        if let Some(edit) = edit.write().as_mut().filter(|edit| edit.key == key) {
                            edit.saving = false;
                            edit.error = Some(error.to_string());
                        }
                    }
                }
            });
        }
    });

    let delete_session = connection.session.clone();
    let can_pin = connection.server.can("PIN_MESSAGES");
    let mut pin_busy = use_signal(|| false);
    let mut pin_error = use_signal(|| false);
    let mut pin_revision = use_signal(|| 0u64);
    let session = connection.session.clone();
    let toggle_pin = move |(id, pinned): (i64, bool)| {
        if !can_pin || pin_busy() {
            return;
        }
        pin_busy.set(true);
        pin_error.set(false);
        let session = session.clone();
        spawn(async move {
            // A pins list is a snapshot. Avoid reversing a change already made
            // by another member. The server has no atomic set-to-value route.
            let result = match session.message(id).await {
                Ok(current) if current.pinned == pinned => session.toggle_pin(id).await,
                Ok(_) => Ok(()),
                Err(error) => Err(error),
            };
            if result.is_ok() {
                if let Some(message) = messages.write().values_mut().find(|m| m.id == id) {
                    message.pinned = !pinned;
                }
                pin_revision += 1;
            } else {
                pin_error.set(true);
            }
            pin_busy.set(false);
        });
    };
    let toggle_pin = use_callback(toggle_pin);
    let active = edit.read();
    let timeline_id = format!("chat-timeline-{}", dioxus::core::current_scope_id().0);
    #[cfg(not(all(feature = "native", not(target_arch = "wasm32"))))]
    use_timeline_scroll(timeline_id.clone());
    rsx! {
        div { class: "chat", style: preferences.read().chat_style(),
            browse::Browse {
                connection: connection.clone(), channel_id, channel_name: channel_name.clone(),
                members, direct_message, pin_revision, pin_busy, toggle_pin,
            }
            if pin_error() {
                p { class: "error", role: "alert", "Could not change the pin. Check channel permissions." }
            }
            section { class: "timeline", id: "{timeline_id}", aria_label: "Messages",
                "data-follow-bottom": "",
                div { class: "timeline-content",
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
                        let is_author = own_user_id == message.user_id;
                        let mentioned_you = !direct_message && !is_author
                            && mentions::mentions_user(&message.content, own_user_id);
                        let can_delete = is_author || connection.server.can("MANAGE_MESSAGES");
                        let message_id = message.id;
                        let key = (message.created_at, message_id);
                        let text = plain_text(&message.content);
                        let can_edit = is_author && message.editable != Some(false);
                        let current_edit = active.as_ref().filter(|edit| edit.key == key);
                        let initial_draft = text.clone();
                        rsx! {
                            Fragment { key: "{message.id}",
                                if new_day {
                                    div { class: "day-rule", role: "separator",
                                        span { class: "day-line" }
                                        span { "{sent.day.label(today())}" }
                                        span { class: "day-line" }
                                    }
                                }
                                article { class: if mentioned_you { "message mentioned" } else { "message" },
                                    crate::voice::Avatar {
                                        user_id: message.user_id,
                                        name: author.clone(),
                                        url: photo,
                                        size: "",
                                    }
                                    div { class: "message-body",
                                        div { class: "message-head",
                                            strong { title: "{author}", "{author}" }
                                            time { title: "{sent.label(today())}", aria_label: "{sent.label(today())}", "{sent.clock()}" }
                                            if mentioned_you {
                                                span { class: "mention-marker", "Mentioned you" }
                                            }
                                            span { class: "message-actions", role: "group", aria_label: "Message actions",
                                                if !text.trim().is_empty() {
                                                    CopyMessage { text: text.clone() }
                                                }
                                                if can_pin {
                                                    browse::Pin { id: message_id, pinned: message.pinned, busy: pin_busy(), toggle_pin }
                                                } else if message.pinned {
                                                    span { class: "secondary", "Pinned" }
                                                }
                                                if can_react {
                                                    button {
                                                        class: "icon-button message-action chat-action-reaction", r#type: "button",
                                                        aria_label: "Add reaction", title: "Add reaction",
                                                        disabled: reaction_busy(),
                                                        onclick: move |_| reaction_picker.set(Some(message_id)),
                                                        Svg { icon: Icon::Smile, size: 16 }
                                                    }
                                                }
                                                if let Some(current) = current_edit {
                                                    button {
                                                        class: "icon-button message-action", r#type: "button",
                                                        aria_label: "Save changes", title: "Save changes",
                                                        disabled: current.saving || current.draft.trim().is_empty()
                                                            || current.draft.trim() == text.trim(),
                                                        onclick: move |_| save_edit.call(()),
                                                        Svg { icon: Icon::Save, size: 16 }
                                                    }
                                                    button {
                                                        class: "icon-button message-action", r#type: "button",
                                                        aria_label: "Cancel edit", title: "Cancel edit",
                                                        disabled: current.saving,
                                                        onclick: move |_| edit.set(None),
                                                        Svg { icon: Icon::Close, size: 16 }
                                                    }
                                                } else if can_edit {
                                                    button {
                                                        class: "icon-button message-action chat-action-edit", r#type: "button",
                                                        aria_label: "Edit message", title: "Edit message",
                                                        disabled: active.is_some() || deleting(),
                                                        onclick: move |_| {
                                                            edit.set(Some(MessageEdit {
                                                                key,
                                                                draft: initial_draft.clone(),
                                                                saving: false,
                                                                error: None,
                                                            }));
                                                        },
                                                        Svg { icon: Icon::Pencil, size: 16 }
                                                    }
                                                }
                                                if can_delete {
                                                    button {
                                                        class: "icon-button message-action chat-action-delete", r#type: "button",
                                                        aria_label: "Delete message", title: "Delete message",
                                                        disabled: deleting() || current_edit.is_some(),
                                                        onclick: move |_| deletion.set(Some(Deletion::Message(message_id))),
                                                        Svg { icon: Icon::Trash, size: 16 }
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(current) = current_edit {
                                            div { class: "composer-editor message-edit",
                                                if !cfg!(feature = "native") {
                                                    div { class: "composer-sizer", aria_hidden: "true", "{current.draft} " }
                                                }
                                                textarea {
                                                    aria_label: "Edit message",
                                                    autofocus: true,
                                                    rows: "1",
                                                    "data-grow": "",
                                                    disabled: current.saving.then_some(true),
                                                    value: "{current.draft}",
                                                    oninput: move |event| {
                                                        if let Some(edit) = edit.write().as_mut() {
                                                            edit.draft = event.value();
                                                            edit.error = None;
                                                        }
                                                    },
                                                    onkeydown: move |event| {
                                                        if event.key() == Key::Escape
                                                            && edit.peek().as_ref().is_some_and(|edit| !edit.saving)
                                                        {
                                                            event.prevent_default();
                                                            edit.set(None);
                                                        }
                                                    },
                                                }
                                            }
                                            if current.saving {
                                                span { class: "secondary", role: "status", "Saving changes…" }
                                            }
                                            if let Some(error) = &current.error {
                                                p { class: "error", role: "alert", "{error}" }
                                            }
                                        } else {
                                            p { class: "chat-message-text", "{text}" }
                                        }
                                        for preview in message.metadata.as_array().into_iter().flatten().take(4) {
                                            {link_preview(&connection, preview)}
                                        }
                                        for attachment in &message.files {
                                            AttachmentCard {
                                                key: "{attachment.name}",
                                                connection: connection.clone(),
                                                file: attachment.clone(),
                                                can_delete: can_delete && !deleting(),
                                                selected_preview,
                                                on_delete: move |id| deletion.set(Some(Deletion::Attachment(id))),
                                            }
                                        }
                                        if !message.reactions.is_empty() {
                                            div { class: "message-reactions", aria_label: "Reactions",
                                                for (emoji, group) in grouped_reactions(message, &members.read(), own_user_id) {
                                                    {
                                                        let display = reaction_label(emoji);
                                                        let count = group.names.len();
                                                        let names = group.names.join(", ");
                                                        let label = format!("{display} · Reacted by {names}");
                                                        let value = emoji.to_owned();
                                                        let url = group.file.map(|file| connection.session.message_file_url(file));
                                                        rsx! {
                                                            span { key: "{emoji}", class: "reaction-with-details",
                                                                button {
                                                                    r#type: "button",
                                                                    class: if group.mine { "reaction-button selected" } else { "reaction-button" },
                                                                    aria_label: "{label}", aria_pressed: group.mine,
                                                                    disabled: !can_react || reaction_busy(),
                                                                    onclick: move |_| react.call((message_id, value.clone())),
                                                                    if let Some(url) = url {
                                                                        img { src: "{url}", alt: "{display}" }
                                                                    } else {
                                                                        span { "{display}" }
                                                                    }
                                                                    span { "{count}" }
                                                                }
                                                                span { class: "reaction-details", aria_hidden: "true", "Reacted by {names}" }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                }
            }
            if let Some(message_id) = reaction_picker() {
                ReactionPicker {
                    key: "{message_id}",
                    connection: connection.clone(),
                    on_close: move |_| reaction_picker.set(None),
                    on_pick: move |emoji| react.call((message_id, emoji)),
                }
            }
            div { class: "composer", role: "form",
                if allow_attachments {
                  FilePicker {
                    class: "attach",
                    title: "Attach a file",
                    kind: ANY_FILE,
                    max_bytes: max_attachment_bytes,
                    disabled: sending() || pasting(),
                    on_pick: move |picked| stage_attachment.call(picked),
                    Svg { icon: Icon::Paperclip }
                  }
                }
                div { class: "composer-input",
                    if let Some(name) = attachment_name {
                        span { class: "chip",
                            {attachment_label(&name)}
                            button {
                                r#type: "button",
                                class: "icon-button",
                                aria_label: "Remove attachment",
                                onclick: move |_| file.set(None),
                                Svg { icon: Icon::Close, size: 14 }
                            }
                        }
                    }
                    if !direct_message && !sending() {
                        MentionSuggestions { draft, members }
                    }
                    div { class: "composer-editor",
                        if !cfg!(feature = "native") {
                            // Match the textarea's wrapping, including an empty trailing line.
                            div { class: "composer-sizer", aria_hidden: "true", "{draft} " }
                        }
                        textarea {
                            onkeydown: {
                                let mut submit = submit.clone();
                                move |event: KeyboardEvent| {
                                    #[cfg(not(target_arch = "wasm32"))]
                                    if allow_attachments && !*sending.peek() && !*pasting.peek()
                                        && crate::clipboard_photo::is_paste_shortcut(&event)
                                    {
                                        pasting.set(true);
                                        spawn(async move {
                                            let result = tokio::task::spawn_blocking(move || {
                                                crate::clipboard_photo::read_desktop(max_attachment_bytes)
                                            }).await;
                                            pasting.set(false);
                                            match result {
                                                Ok(Ok(Some(photo))) => stage_attachment.call(Ok(photo)),
                                                Ok(Ok(None)) => {}
                                                Ok(Err(error)) => stage_attachment.call(Err(error)),
                                                Err(_) => stage_attachment.call(Err("Could not read the pasted photo.".into())),
                                            }
                                        });
                                    }
                                    // Enter sends and Shift+Enter starts a new line, as in the
                                    // React client
                                    if event.key() == Key::Enter && !event.modifiers().shift() {
                                        event.prevent_default();
                                        submit();
                                    }
                                }
                            },
                            onpaste: move |_event: ClipboardEvent| {
                                #[cfg(target_arch = "wasm32")]
                                if allow_attachments
                                    && let Some((photo, name)) = crate::clipboard_photo::browser_file(&_event)
                                {
                                    _event.prevent_default();
                                    if *sending.peek() || *pasting.peek() {
                                        return;
                                    }
                                    pasting.set(true);
                                    spawn(async move {
                                        let result = crate::clipboard_photo::read_browser(photo, name, max_attachment_bytes).await;
                                        pasting.set(false);
                                        stage_attachment.call(result);
                                    });
                                }
                            },
                            aria_label: "{composer_label}",
                            placeholder: "{composer_label}",
                            rows: "1",
                            "data-grow": "",
                            // not `false`: Blitz treats a "disabled" attribute of any value as disabled
                            disabled: sending().then_some(true),
                            value: "{draft}",
                            oninput: move |event| draft.set(event.value()),
                        }
                    }
                }
                button {
                    r#type: "button",
                    class: "primary",
                    onclick: move |_| submit(),
                    disabled: sending() || pasting() || (draft.read().trim().is_empty() && file.read().is_none()),
                    if sending() { "Sending…" } else { "Send" }
                }
            }
            if let Some(action) = deletion() {
                crate::controls::Modal {
                    title: action.prompt(),
                    on_close: move |_| {
                        if !deleting() {
                            deletion.set(None);
                            delete_error.set(None);
                        }
                    },
                    if let Some(error) = delete_error() {
                        p { class: "error", role: "alert", "{error}" }
                    }
                    div { class: "dialog-actions",
                        button {
                            class: "danger-button", r#type: "button", disabled: deleting(),
                            onclick: move |_| {
                                let session = delete_session.clone();
                                deleting.set(true);
                                delete_error.set(None);
                                spawn(async move {
                                    let result = match action {
                                        Deletion::Message(id) => session.delete_message(id).await,
                                        Deletion::Attachment(id) => session.delete_attachment(id).await,
                                    };
                                    deleting.set(false);
                                    match result {
                                        Ok(()) => {
                                            match action {
                                                Deletion::Message(id) => messages.write().retain(|_, message| message.id != id),
                                                Deletion::Attachment(id) => {
                                                    for message in messages.write().values_mut() {
                                                        message.files.retain(|file| file.id != Some(id));
                                                    }
                                                }
                                            }
                                            deletion.set(None);
                                        }
                                        Err(error) => delete_error.set(Some(error.to_string())),
                                    }
                                });
                            },
                            "Delete"
                        }
                        button { r#type: "button", disabled: deleting(),
                            onclick: move |_| {
                                deletion.set(None);
                                delete_error.set(None);
                            }, "Cancel" }
                    }
                }
            }
            if let Some(message) = send_error() {
                p { class: "error composer-error", role: "alert", "{message}" }
            }
            if let Some(message) = reaction_error() {
                p { class: "error composer-error", role: "alert", "{message}" }
            }
        }
    }
}

#[component]
fn CopyMessage(text: String) -> Element {
    let mut result = use_signal(|| None::<bool>);
    let (icon, status) = match result() {
        Some(true) => (Icon::Check, "Copied"),
        Some(false) => (Icon::Copy, "Copy failed"),
        None => (Icon::Copy, ""),
    };
    rsx! {
        button {
            class: if result() == Some(false) { "icon-button message-action danger" } else { "icon-button message-action" },
            r#type: "button",
            title: if status.is_empty() { "Copy message text" } else { status },
            aria_label: "Copy message text",
            onclick: move |_| crate::clipboard_text::copy(text.clone(), move |ok| result.set(Some(ok))),
            Svg { icon, size: 16 }
        }
        span { class: "visually-hidden", aria_live: "polite", "{status}" }
    }
}

#[derive(Default)]
struct ReactionGroup<'a> {
    names: Vec<&'a str>,
    mine: bool,
    file: Option<&'a MessageFile>,
}

fn grouped_reactions<'a>(
    message: &'a Message,
    members: &'a BTreeMap<i64, PublicUser>,
    own_id: i64,
) -> BTreeMap<&'a str, ReactionGroup<'a>> {
    let mut groups = BTreeMap::<_, ReactionGroup>::new();
    for reaction in &message.reactions {
        let group = groups.entry(reaction.emoji.as_str()).or_default();
        let name = match reaction.user_id {
            Some(user_id) => members.get(&user_id).map_or("Unknown member", |member| {
                if member.name == DELETED_USER_NAME {
                    "Deleted user"
                } else {
                    &member.name
                }
            }),
            None => "App reaction",
        };
        group.names.push(name);
        group.mine |= reaction.user_id == Some(own_id);
        group.file = group.file.or(reaction.file.as_ref());
    }
    for group in groups.values_mut() {
        group.names.sort_unstable();
    }
    groups
}

fn reaction_label(emoji: &str) -> String {
    if emoji.is_ascii() {
        format!(":{emoji}:")
    } else {
        emoji.to_owned()
    }
}

const BUILTIN_REACTIONS: &[(&str, &str)] = &[
    ("👍", "Thumbs up"),
    ("👎", "Thumbs down"),
    ("❤️", "Red heart"),
    ("😂", "Laughing tears"),
    ("🎉", "Celebrate party"),
    ("👀", "Eyes looking"),
    ("🔥", "Fire"),
    ("🤔", "Thinking"),
    ("😀", "Grin happy"),
    ("😊", "Smile blush"),
    ("🤣", "Rolling on the floor laughing"),
    ("🙃", "Upside-down face"),
    ("😉", "Wink"),
    ("🥰", "Smiling face with hearts"),
    ("😍", "Heart eyes"),
    ("😎", "Cool sunglasses"),
    ("😅", "Nervous laugh sweat"),
    ("😆", "Squinting laugh"),
    ("🤩", "Star-struck"),
    ("🥳", "Party face"),
    ("😮", "Surprised"),
    ("😱", "Scream shock"),
    ("😭", "Crying"),
    ("😢", "Sad tear"),
    ("😬", "Grimace awkward"),
    ("🙄", "Eye roll"),
    ("😴", "Sleepy"),
    ("😤", "Frustrated"),
    ("😡", "Angry"),
    ("🤯", "Mind blown"),
    ("🫠", "Melting face"),
    ("🫡", "Salute"),
    ("👏", "Clap applause"),
    ("🙌", "Raised hands hooray"),
    ("🙏", "Thanks folded hands"),
    ("🤝", "Handshake agreement"),
    ("💪", "Strong flex"),
    ("👌", "Okay hand"),
    ("✌️", "Peace victory"),
    ("👋", "Wave hello"),
    ("💯", "Hundred points"),
    ("✅", "Check mark done"),
    ("❌", "Cross mark no"),
    ("❓", "Question mark"),
    ("❗", "Exclamation mark"),
    ("💡", "Light bulb idea"),
    ("✨", "Sparkles"),
    ("⭐", "Star"),
    ("🚀", "Rocket launch"),
    ("🏆", "Trophy winner"),
    ("🎯", "Bullseye target"),
    ("💥", "Explosion boom"),
    ("⚡", "Lightning bolt"),
    ("🫶", "Heart hands"),
    ("💜", "Purple heart"),
    ("💙", "Blue heart"),
    ("💚", "Green heart"),
    ("💛", "Yellow heart"),
    ("🍿", "Popcorn"),
    ("☕", "Coffee"),
    ("🍕", "Pizza"),
    ("🎮", "Video game controller"),
    ("🎵", "Music note"),
    ("🫂", "Hug people"),
];

#[component]
fn ReactionPicker(
    connection: Connection,
    on_close: EventHandler<()>,
    on_pick: EventHandler<String>,
) -> Element {
    let session = connection.session.clone();
    let catalog = use_resource(move || {
        let session = session.clone();
        async move {
            let mut emojis = session.reaction_emojis().await?;
            emojis.sort_by(|a, b| a.name.cmp(&b.name));
            Ok::<_, accordance_api::Error>(emojis)
        }
    });
    let mut search = use_signal(String::new);
    let filter = search.read().trim().to_lowercase();
    let catalog = catalog.read();
    let built_ins: Vec<_> = BUILTIN_REACTIONS
        .iter()
        .filter(|(emoji, label)| emoji.contains(&filter) || label.to_lowercase().contains(&filter))
        .collect();
    let server_emojis: Vec<_> = match catalog.as_ref() {
        Some(Ok(emojis)) => emojis
            .iter()
            .filter(|emoji| emoji.name.to_lowercase().contains(&filter))
            .collect(),
        _ => Vec::new(),
    };
    rsx! {
        crate::controls::Modal { title: "Add reaction", on_close,
            label { class: "field",
                "Search emojis"
                input {
                    r#type: "search", placeholder: "Search by name or emoji", value: "{search}",
                    oninput: move |event| search.set(event.value()),
                }
            }
            div { class: "reaction-catalog",
                if !built_ins.is_empty() {
                    h3 { class: "reaction-section-heading", "Built-in emojis" }
                    div { class: "reaction-picker-grid",
                        for &(emoji, label) in built_ins {
                            button {
                                key: "{emoji}", class: "reaction-button", r#type: "button",
                                title: label, aria_label: label,
                                onclick: move |_| on_pick.call(emoji.to_owned()),
                                "{emoji}"
                            }
                        }
                    }
                } else if server_emojis.is_empty() && catalog.as_ref().is_some() {
                    p { class: "secondary", "No matching emojis." }
                }
                match catalog.as_ref() {
                    Some(Ok(_)) if !server_emojis.is_empty() => rsx! {
                        h3 { class: "reaction-section-heading", "Server emojis" }
                        div { class: "reaction-picker-grid",
                            for emoji in server_emojis {
                                {
                                    let name = emoji.name.clone();
                                    let label = reaction_label(&name);
                                    let url = connection.session.message_file_url(&emoji.file);
                                    rsx! {
                                        button {
                                            key: "{emoji.id}", class: "reaction-button", r#type: "button",
                                            title: "{label}", aria_label: "{label}",
                                            onclick: move |_| on_pick.call(name.clone()),
                                            img { src: "{url}", alt: "{label}", loading: "lazy" }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    Some(Err(_)) => rsx! { p { class: "secondary", "Could not load server emojis." } },
                    None => rsx! { p { class: "secondary", role: "status", "Loading server emojis…" } },
                    _ => rsx! {},
                }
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

#[cfg(not(all(feature = "native", not(target_arch = "wasm32"))))]
fn use_timeline_scroll(id: String) {
    let observer = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None::<document::Eval>)));
    let cleanup = observer.clone();
    use_effect(move || {
        observer.set(Some(document::eval(&format!(
            "const timeline = document.getElementById('{id}');\n{}",
            include_str!("chat_scroll.js"),
        ))));
    });
    use_drop(move || {
        if let Some(observer) = cleanup.take() {
            let _ = observer.send(());
        }
    });
}

fn insert_message(history: &mut BTreeMap<(i64, i64), Message>, message: Message) {
    history.insert((message.created_at, message.id), message);
    if history.len() > MAX_MESSAGES {
        history.pop_first();
    }
}

#[component]
fn MentionSuggestions(
    mut draft: Signal<String>,
    members: ReadSignal<BTreeMap<i64, PublicUser>>,
) -> Element {
    let suggestions = mentions::suggestions(&draft.read(), &members.read());
    rsx! {
        if !suggestions.is_empty() {
            div { class: "mention-suggestions", role: "group", aria_label: "Mention a member",
                for name in suggestions {
                    button {
                        key: "{name}", class: "quiet", r#type: "button",
                        onclick: {
                            let name = name.clone();
                            move |_| {
                                let mut text = draft.write();
                                if let Some((offset, _)) = mentions::trailing_query(&text) {
                                    text.truncate(offset + 1);
                                    text.push_str(&name);
                                    text.push(' ');
                                }
                            }
                        },
                        "@{name}"
                    }
                }
            }
        }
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

#[derive(Clone, Copy)]
enum Deletion {
    Message(i64),
    Attachment(i64),
}

impl Deletion {
    fn prompt(self) -> &'static str {
        match self {
            Self::Message(_) => "Delete this message and its attachments?",
            Self::Attachment(_) => "Delete this attachment?",
        }
    }
}

fn is_image_attachment(file: &MessageFile) -> bool {
    let mime = file.mime_type.as_deref().unwrap_or_default();
    if matches!(
        mime.split(';').next().unwrap_or_default(),
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/avif"
    ) {
        return true;
    }

    if matches!(mime, "" | "application/octet-stream") {
        return [&file.name, &file.original_name].iter().any(|name| {
            name.rsplit_once('.').is_some_and(|(_, extension)| {
                matches!(
                    extension.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif"
                )
            })
        });
    }
    false
}

// Keep the extension visible even when the filename has to be ellipsized.
fn attachment_label(name: &str) -> Element {
    let (stem, suffix) = name
        .rfind('.')
        .filter(|&i| i > 0 && (2..=11).contains(&(name.len() - i)))
        .map_or((name, ""), |i| name.split_at(i));
    rsx! {
        span { class: "attachment-name", title: "{name}",
            span { "{stem}" }
            if !suffix.is_empty() {
                span { "{suffix}" }
            }
        }
    }
}

#[component]
fn AttachmentCard(
    connection: Connection,
    file: MessageFile,
    can_delete: bool,
    selected_preview: Signal<Option<String>>,
    on_delete: EventHandler<i64>,
) -> Element {
    let url = connection.session.attachment_url(&file);
    let expanded = selected_preview.read().as_deref() == Some(file.name.as_str());
    let video = matches!(file.mime_type.as_deref(), Some("video/mp4" | "video/webm"));
    let image = is_image_attachment(&file);
    let can_preview = image || (video && cfg!(any(target_arch = "wasm32", feature = "desktop")));

    let delete_id = file.id.filter(|_| can_delete);
    let toggle = {
        let name = file.name.clone();
        move |_| selected_preview.set((!expanded).then(|| name.clone()))
    };
    let preview_label = if expanded {
        "Close preview"
    } else {
        "Preview attachment"
    };

    rsx! {
        div { class: "message-attachment",
            div { class: "attachment-row",
                div { class: "attachment-file",
                    a {
                        class: "file-card",
                        href: "{url}", target: "_blank", rel: "noopener noreferrer",
                        Svg { icon: Icon::Paperclip, size: 22 }
                        {attachment_label(&file.original_name)}
                    }
                    DownloadAttachment { connection: connection.clone(), file: file.clone() }
                }
                span { class: "attachment-actions",
                    if can_preview {
                        button {
                            class: if expanded { "icon-button attachment-action chat-action-preview selected" } else { "icon-button attachment-action chat-action-preview" },
                            r#type: "button",
                            aria_expanded: expanded,
                            aria_label: preview_label,
                            title: preview_label,
                            onclick: toggle.clone(),
                            Svg { icon: Icon::Eye }
                        }
                    }
                    if let Some(id) = delete_id {
                        button {
                            class: "icon-button attachment-action chat-action-delete", r#type: "button",
                            aria_label: "Delete attachment", title: "Delete attachment",
                            onclick: move |_| on_delete.call(id),
                            Svg { icon: Icon::Trash }
                        }
                    }
                }
            }
            if expanded {
                div { class: "attachment-preview-frame",
                    AttachmentPreview { key: "full-{file.name}", connection, file, video, compact: false }
                }
            } else if image {
                button {
                    class: "compact-preview attachment-thumbnail", r#type: "button",
                    aria_label: "Expand image preview", title: "Expand image preview", aria_expanded: false,
                    onclick: toggle,
                    AttachmentPreview { key: "compact-{file.name}", connection, file, video: false, compact: true }
                }
            }

        }
    }
}

fn link_preview(connection: &Connection, preview: &serde_json::Value) -> Element {
    let Some(url) = preview["url"]
        .as_str()
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
    else {
        return rsx! {};
    };
    let media_type = preview["mediaType"].as_str().unwrap_or_default();
    let direct_image = matches!(media_type, "image" | "photo");
    let video = media_type == "video"
        || media_type.starts_with("video.")
        || preview["videos"]
            .as_array()
            .is_some_and(|videos| !videos.is_empty());
    let artwork = preview["images"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|url| url.as_str());
    // Automatic media requests go through the configured server's signed media proxy.
    let thumbnail = artwork
        .chain(direct_image.then(|| preview["proxyUrl"].as_str()).flatten())
        .find(|url| url.starts_with("/media-proxy?"))
        .map(|path| connection.session.server().http(path));
    let title = preview["title"]
        .as_str()
        .filter(|text| !text.is_empty())
        .unwrap_or(url);
    let subtitle = preview["siteName"].as_str().filter(|text| !text.is_empty());
    let description = preview["description"]
        .as_str()
        .filter(|text| !text.is_empty());

    rsx! {
        a { class: "compact-preview link-preview", href: "{url}", target: "_blank",
            rel: "noopener noreferrer", title: "{title}",
            div { class: "link-preview-art",
                if let Some(thumbnail) = thumbnail.as_deref() {
                    img { src: "{thumbnail}", alt: "", loading: "lazy", decoding: "async" }
                }
                if video || thumbnail.is_none() {
                    span { class: "link-preview-symbol", aria_hidden: "true",
                        Svg { icon: if video { Icon::Play } else if direct_image { Icon::Picture } else { Icon::Link } }
                    }
                }
            }
            div { class: "link-preview-copy",
                if let Some(site) = subtitle {
                    span { class: "link-preview-site", "{site}" }
                }
                strong { "{title}" }
                if let Some(description) = description {
                    span { class: "link-preview-description", "{description}" }
                }
            }
        }
    }
}

#[component]
fn DownloadAttachment(connection: Connection, file: MessageFile) -> Element {
    let mut task = use_signal(|| None::<dioxus::core::Task>);
    let mut progress = use_signal(|| None::<u64>);
    let mut problem = use_signal(|| None::<String>);
    let busy = task().is_some();
    let label = if busy {
        "Cancel download"
    } else {
        "Download attachment"
    };

    rsx! {
        button {
            class: "icon-button attachment-action chat-action-download", r#type: "button",
            aria_label: label, title: label,
            onclick: move |_| {
                if let Some(active) = task.take() {
                    active.cancel();
                    progress.set(None);
                    return;
                }
                let session = connection.session.clone();
                let file = file.clone();
                problem.set(None);
                task.set(Some(spawn(async move {
                    let mut report = move |received: u64, total: Option<u64>| {
                        let percent = total.filter(|size| *size > 0)
                            .map(|size| received.saturating_mul(100).saturating_div(size).min(100));
                        if *progress.peek() != percent {
                            progress.set(percent);
                        }
                    };
                    let result = save_attachment(session, file, &mut report).await;
                    task.set(None);
                    progress.set(None);
                    if let Err(error) = result {
                        problem.set(Some(error));
                    }
                })));
            },
            Svg { icon: if busy { Icon::Close } else { Icon::Download } }
        }
        if busy {
            if let Some(percent) = progress() {
                span {
                    class: "attachment-status", role: "progressbar",
                    aria_label: "Download progress", aria_valuenow: percent, "{percent}%"
                }
            } else {
                span { class: "attachment-status", role: "status", "Preparing download…" }
            }
        }
        if let Some(error) = problem() {
            span { class: "attachment-status error", role: "alert", "{error}" }
        }
    }
}

fn attachment_save_name(original: &str) -> String {
    let name = original.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name.chars().filter(|ch| !ch.is_control()).collect();
    if name.trim().is_empty() || name == "." || name == ".." {
        "attachment".into()
    } else {
        name
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn save_attachment(
    session: accordance_api::Session,
    file: MessageFile,
    report: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let Some(destination) = rfd::AsyncFileDialog::new()
        .set_title("Save attachment")
        .set_file_name(attachment_save_name(&file.original_name))
        .save_file()
        .await
    else {
        return Ok(());
    };
    session
        .download_attachment(&file, destination.path().to_owned(), report)
        .await
        .map_err(|error| error.to_string())
}

#[cfg(target_arch = "wasm32")]
async fn save_attachment(
    session: accordance_api::Session,
    file: MessageFile,
    _report: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    use wasm_bindgen::JsCast;

    let failure = |_| "Could not start the browser download.".to_owned();
    let blob = session
        .download_attachment(&file)
        .await
        .map_err(|error| error.to_string())?;
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or_else(|| "No browser document is available.".to_owned())?;
    let body = document
        .body()
        .ok_or_else(|| "No browser document is available.".to_owned())?;
    let anchor = document
        .create_element("a")
        .map_err(failure)?
        .unchecked_into::<web_sys::HtmlAnchorElement>();
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(failure)?;
    if let Err(error) = body.append_child(&anchor) {
        let _ = web_sys::Url::revoke_object_url(&url);
        return Err(failure(error));
    }
    anchor.set_href(&url);
    anchor.set_download(&attachment_save_name(&file.original_name));
    anchor.click();
    anchor.remove();
    gloo_timers::callback::Timeout::new(10_000, move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    })
    .forget();
    Ok(())
}

#[component]
fn AttachmentPreview(
    connection: Connection,
    file: MessageFile,
    video: bool,
    compact: bool,
) -> Element {
    let alt = file.original_name.clone();
    #[cfg(target_arch = "wasm32")]
    if compact {
        return rsx! { BrowserAttachmentThumbnail { connection, file } };
    }
    let preview = use_resource(move || {
        let session = connection.session.clone();
        let file = file.clone();
        async move {
            #[cfg(target_arch = "wasm32")]
            let result = session
                .attachment_browser_session(true)
                .await
                .map(|_| session.attachment_url(&file));
            #[cfg(not(target_arch = "wasm32"))]
            let result = if compact {
                session.attachment_thumbnail(&file).await
            } else {
                session.attachment_preview(&file).await
            };
            result.map_err(|error| error.to_string())
        }
    });
    if compact {
        return match preview.read().as_ref() {
            Some(Ok(src)) => rsx! { img { class: "compact-preview-image", src: "{src}", alt } },
            _ => rsx! { Svg { icon: Icon::Picture, size: 24 } },
        };
    }
    match preview.read().as_ref() {
        Some(Ok(src)) if video => rsx! {
            video { class: "attachment-preview", src: "{src}", controls: true, playsinline: true,
                preload: "metadata",
            }
        },
        Some(Ok(src)) => rsx! {
            img { class: "attachment-preview", src: "{src}", alt: "{alt}" }
        },
        Some(Err(error)) => rsx! { p { class: "error", role: "alert", "{error}" } },
        None => rsx! { p { role: "status", "Loading preview…" } },
    }
}

#[cfg(target_arch = "wasm32")]
#[component]
fn BrowserAttachmentThumbnail(connection: Connection, file: MessageFile) -> Element {
    let url = connection.session.attachment_thumbnail_url(&file);
    let mut retry = use_signal(|| false);
    let mut unavailable = use_signal(|| false);
    let source = if retry() {
        format!("{url}&retry=1")
    } else {
        url
    };

    if unavailable() {
        return rsx! { Svg { icon: Icon::Picture, size: 24 } };
    }
    rsx! {
        img {
            class: "compact-preview-image", src: source, alt: "{file.original_name}",
            loading: "lazy", decoding: "async",
            onerror: move |_| {
                if retry() {
                    unavailable.set(true);
                } else {
                    let session = connection.session.clone();
                    spawn(async move {
                        if session.attachment_browser_session(true).await.is_ok() {
                            retry.set(true);
                        } else {
                            unavailable.set(true);
                        }
                    });
                }
            }
        }
    }
}
