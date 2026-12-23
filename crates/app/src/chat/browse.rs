//! Read-only context keeps search navigation separate from the live composer and draft.
use super::*;
use accordance_api::types::MessageSearch;

#[component]
pub(super) fn Pin(id: i64, pinned: bool, busy: bool, toggle_pin: Callback<(i64, bool)>) -> Element {
    let label = if pinned { "Unpin" } else { "Pin" };
    rsx! {
        button { class: "quiet pin-action", disabled: busy, title: "{label} message",
            onclick: move |_| toggle_pin.call((id,pinned)), "{label}"
        }
    }
}

#[derive(Clone, PartialEq)]
enum Panel {
    Search(String),
    Pins,
}

fn valid_query(query: &str) -> bool {
    (2..=24).contains(&query.trim().to_lowercase().encode_utf16().count())
}

#[component]
pub(super) fn Browse(
    connection: Connection,
    channel_id: i64,
    channel_name: String,
    members: ReadSignal<BTreeMap<i64, PublicUser>>,
    direct_message: bool,
    pin_revision: Signal<u64>,
    pin_busy: Signal<bool>,
    toggle_pin: Callback<(i64, bool)>,
) -> Element {
    let mut draft = use_signal(String::new);
    let mut panel = use_signal(|| None::<Panel>);
    let mut generation = use_signal(|| 0u64);
    let mut open = move |next| {
        generation += 1;
        panel.set(Some(next));
    };
    let mut search = move || {
        if valid_query(&draft.read()) {
            open(Panel::Search(draft.read().trim().to_owned()));
        }
    };
    // A fresh keyed child drops the previous request and any selected result.
    let request = panel().map(|current| {
        let revision = if current == Panel::Pins {
            pin_revision()
        } else {
            0
        };
        (generation(), revision, current)
    });
    rsx! {
        div { class: "browse-bar",
            if !direct_message {
                input { placeholder: "Search all channels", aria_label: "Search all channels",
                    value: "{draft}", oninput: move |e| draft.set(e.value()),
                    onkeydown: move |e| if e.key() == Key::Enter { search(); }
                }
                button { class: "quiet", disabled: !valid_query(&draft.read()),
                    onclick: move |_| search(), "Search"
                }
            }
            button { class: "quiet", onclick: move |_| open(Panel::Pins), "Pins" }
            if panel.read().is_some() {
                button { class: "quiet", onclick: move |_| panel.set(None), "Close" }
            }
        }
        if !draft.read().is_empty() && !valid_query(&draft.read()) {
            small { class: "secondary", "Enter 2–24 characters." }
        }
        for (request_id, revision, current) in request.into_iter() {
            Results { key: "{request_id}-{revision}",
                connection: connection.clone(), channel_id, channel_name: channel_name.clone(),
                members, panel: current, pin_busy, toggle_pin
            }
        }
    }
}

enum Matches {
    Pins(Vec<Message>),
    Search(MessageSearch),
}

fn summary(message: &Message) -> String {
    let mut text = plain_text(&message.content);
    for file in &message.files {
        text.push_str(&format!(" [{}]", file.original_name));
    }
    text
}

#[component]
fn Results(
    connection: Connection,
    channel_id: i64,
    channel_name: String,
    members: ReadSignal<BTreeMap<i64, PublicUser>>,
    panel: Panel,
    pin_busy: Signal<bool>,
    toggle_pin: Callback<(i64, bool)>,
) -> Element {
    let mut target = use_signal(|| None::<(i64, String)>);
    let session = connection.session.clone();
    let title = match &panel {
        Panel::Pins => format!("Pins in {channel_name}"),
        Panel::Search(term) => format!("Results for “{term}”"),
    };
    let results = use_resource(move || {
        let session = session.clone();
        let panel = panel.clone();
        async move {
            match panel {
                Panel::Pins => session.pinned_messages(channel_id).await.map(Matches::Pins),
                Panel::Search(query) => session.search_messages(&query).await.map(Matches::Search),
            }
        }
    });
    if let Some((id, name)) = target() {
        return rsx! {
            section { class: "browse-panel",
                button { class: "quiet", onclick: move |_| target.set(None), "Back to results" }
                strong { " {name}" }
                ContextView { connection, id, members }
            }
        };
    }
    let loaded = results.read();
    let rows = match loaded.as_ref() {
        None => rsx! { p { role: "status", "Loading…" } },
        Some(Err(error)) => rsx! { p { class: "error", role: "alert", "{error}" } },
        Some(Ok(Matches::Pins(pins))) => rsx! {
            if pins.is_empty() { p { class: "secondary", "No pinned messages." } }
            for message in pins {
                {
                    let id = message.id;
                    let name = channel_name.clone();
                    rsx! {
                        div { class: "browse-row", key: "{id}",
                            button { class: "quiet browse-hit", onclick: move |_| target.set(Some((id,name.clone()))),
                                "{summary(message)}"
                            }
                            if connection.server.can("PIN_MESSAGES") && message.parent_message_id.is_none() {
                                Pin { id, pinned: true, busy: pin_busy(), toggle_pin }
                            }
                        }
                    }
                }
            }
        },
        Some(Ok(Matches::Search(found))) => rsx! {
            if found.messages.is_empty() && found.files.is_empty() {
                p { class: "secondary", "No matches." }
            }
            if found.truncated { p { class: "secondary", "Only some matches are shown. Narrow your search." } }
            for hit in &found.messages {
                {
                    let id = hit.id;
                    let name = hit.channel_name.clone();
                    rsx! {
                        button { class: "quiet browse-hit", onclick: move |_| target.set(Some((id,name.clone()))),
                            strong { "{hit.channel_name} · " }
                            if hit.parent_message_id.is_some() { "Reply · " }
                            "{hit.plain_content}"
                        }
                    }
                }
            }
            for hit in &found.files {
                {
                    let id = hit.message_id;
                    let name = hit.channel_name.clone();
                    rsx! {
                        button { class: "quiet browse-hit", onclick: move |_| target.set(Some((id,name.clone()))),
                            strong { "{hit.channel_name} · File · " }
                            "{hit.file.original_name}"
                        }
                    }
                }
            }
        },
    };
    rsx! { section { class: "browse-panel", strong { "{title}" } {rows} } }
}

// Keep the selection visible without relying on browser-only scroll APIs.
fn context_messages(hit: Message, mut page: Vec<Message>) -> Vec<Message> {
    page.retain(|message| message.id != hit.id);
    page.sort_by_key(|m| (Some(m.id) != hit.parent_message_id, m.created_at, m.id));
    page.insert(0, hit);
    page
}

#[component]
fn ContextView(
    connection: Connection,
    id: i64,
    members: ReadSignal<BTreeMap<i64, PublicUser>>,
) -> Element {
    let session = connection.session.clone();
    let preview = use_signal(|| None::<String>);
    let context = use_resource(move || {
        let session = session.clone();
        async move {
            // A file result only identifies its owning message, which may be a reply.
            let hit = session.message(id).await?;
            let root = hit.parent_message_id.unwrap_or(id);
            let page = session.messages_around(hit.channel_id, root).await?;
            Ok::<_, accordance_api::Error>(context_messages(hit, page.messages))
        }
    });
    let loaded = context.read();
    let messages = match loaded.as_ref() {
        None => return rsx! { p { role: "status", "Opening message…" } },
        Some(Err(error)) => return rsx! { p { class: "error", role: "alert", "{error}" } },
        Some(Ok(value)) => value,
    };
    let hit = &messages[0];
    let today = LocalTime::now().day;
    rsx! {
        for message in messages {
            {
                let author = members.read().get(&message.user_id).map(|m| m.name.clone()).unwrap_or_else(|| "Unknown user".into());
                let sent = LocalTime::from_millis(message.created_at);
                rsx! {
                    article { class: if message.id == id { "browse-focus" } else { "browse-neighbor" },
                        if message.id == id {
                            strong { if hit.parent_message_id.is_some() { "Matched reply · " } else { "Selected message · " } }
                        } else if Some(message.id) == hit.parent_message_id {
                            strong { "Thread parent · " }
                        }
                        strong { "{author}" }
                        time { class: "secondary", " · {sent.label(today)}" }
                        div { "{plain_text(&message.content)}" }
                        for file in &message.files {
                            AttachmentCard { connection: connection.clone(), file: file.clone(), can_delete: false,
                                selected_preview: preview, on_delete: |_| {} }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn search_lengths_follow_server_utf16_limits() {
    assert!(!valid_query(" a "));
    assert!(valid_query("🎤"));
    assert!(valid_query(&"🎤".repeat(12)));
    assert!(!valid_query(&"🎤".repeat(13)));
}

#[test]
fn selection_and_parent_precede_chronological_context_without_duplicates() {
    let message = |id: i64, parent: Option<i64>| -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "channelId": 1, "userId": 2, "content": "", "files": [],
            "parentMessageId": parent, "createdAt": id
        }))
        .unwrap()
    };
    let ids = |hit| {
        context_messages(
            hit,
            vec![message(3, None), message(2, None), message(1, None)],
        )
        .into_iter()
        .map(|m| m.id)
        .collect::<Vec<_>>()
    };
    assert_eq!(ids(message(2, None)), [2, 1, 3]);
    assert_eq!(ids(message(4, Some(2))), [4, 2, 1, 3]);
}
