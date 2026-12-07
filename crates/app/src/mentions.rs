//! User mentions use the existing chat HTML format, with stable member IDs.

use accordance_api::types::{DELETED_USER_NAME, PublicUser};
use std::collections::BTreeMap;

pub fn names(members: &BTreeMap<i64, PublicUser>) -> BTreeMap<&str, Option<i64>> {
    let mut names = BTreeMap::new();
    for member in members.values() {
        if member.name.is_empty()
            || member.name == DELETED_USER_NAME
            || member.name.contains(['@', '\n', '\r'])
            || member.is_system_account()
        {
            continue;
        }
        names
            .entry(member.name.as_str())
            .and_modify(|id| *id = None)
            .or_insert(Some(member.id));
    }
    names
}

fn starts_at(text: &str, offset: usize) -> bool {
    text[..offset]
        .chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '"' | '\''))
}

pub fn trailing_query(text: &str) -> Option<(usize, &str)> {
    let offset = text.rfind('@')?;
    let query = &text[offset + 1..];
    (starts_at(text, offset) && !query.contains('\n')).then_some((offset, query))
}

pub fn suggestions(text: &str, members: &BTreeMap<i64, PublicUser>) -> Vec<String> {
    let Some((_, query)) = trailing_query(text) else {
        return Vec::new();
    };
    let query = query.to_lowercase();
    names(members)
        .into_iter()
        .filter(|(name, id)| id.is_some() && name.to_lowercase().starts_with(&query))
        .take(6)
        .map(|(name, _)| name.to_owned())
        .collect()
}

pub fn message_html(text: &str, names: &BTreeMap<&str, Option<i64>>) -> String {
    let mut html = String::from("<p>");
    let mut pending = 0;
    for (offset, _) in text.match_indices('@') {
        if offset < pending || !starts_at(text, offset) {
            continue;
        }
        let rest = &text[offset + 1..];
        let Some((name, id)) = names
            .iter()
            .filter_map(|(&name, &id)| {
                let suffix = rest.strip_prefix(name)?;
                suffix
                    .chars()
                    .next()
                    .is_none_or(|c| {
                        c.is_whitespace()
                            || matches!(
                                c,
                                '.' | ',' | '!' | '?' | ':' | ';' | ')' | ']' | '}' | '"' | '\''
                            )
                    })
                    .then_some((name, id))
            })
            .max_by_key(|(name, _)| name.len())
        else {
            continue;
        };
        let Some(id) = id else { continue };
        html.push_str(&html_escape::encode_text(&text[pending..offset]).replace('\n', "<br>"));
        html.push_str(&format!(
            r#"<span class="mention" data-type="mention" data-user-id="{id}">@{}</span>"#,
            html_escape::encode_text(name)
        ));
        pending = offset + 1 + name.len();
    }
    html.push_str(&html_escape::encode_text(&text[pending..]).replace('\n', "<br>"));
    html.push_str("</p>");
    html
}

fn user_id(tag: &str) -> Option<i64> {
    let mut attributes = tag.strip_prefix("span ")?;
    let mut mention = false;
    let mut id = None;
    while let Some((key, tail)) = attributes.trim_start().split_once('=') {
        let (value, tail) = tail.strip_prefix('"')?.split_once('"')?;
        match key {
            "data-type" => mention = value == "mention",
            "data-user-id" => id = value.parse().ok(),
            _ => {}
        }
        attributes = tail;
    }
    mention.then_some(id).flatten()
}

fn tags(html: &str) -> impl Iterator<Item = (&str, &str)> {
    html.split('<')
        .skip(1)
        .filter_map(|part| part.split_once('>'))
}

pub fn mentions_user(html: &str, id: i64) -> bool {
    tags(html).any(|(tag, _)| user_id(tag) == Some(id))
}

pub fn preserved_names(html: &str) -> BTreeMap<String, Option<i64>> {
    let mut names = BTreeMap::new();
    for (tag, text) in tags(html) {
        if let (Some(id), Some(label)) = (user_id(tag), text.strip_prefix('@'))
            && !label.is_empty()
        {
            let label = html_escape::decode_html_entities(label).into_owned();
            names
                .entry(label)
                .and_modify(|old_id| {
                    if *old_id != Some(id) {
                        *old_id = None;
                    }
                })
                .or_insert(Some(id));
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_user_mentions_without_enabling_markup_or_email_mentions() {
        let names = BTreeMap::from([("Ada", Some(7)), ("Ada Lovelace", Some(8)), ("Alex", None)]);
        let html = message_html("Hi @Ada Lovelace!\na@Ada.test @Alex <b>", &names);
        assert!(mentions_user(&html, 8));
        assert!(!mentions_user(&html, 7));
        assert!(html.contains("a@Ada.test @Alex &lt;b&gt;"));
        assert_eq!(preserved_names(&html)["Ada Lovelace"], Some(8));
    }

    #[test]
    fn detects_only_user_mention_tags() {
        assert!(mentions_user(
            r#"<span data-user-id="3" class="mention" data-type="mention">@a</span>"#,
            3
        ));
        assert!(!mentions_user(
            r#"&lt;span data-type="mention" data-user-id="3"&gt; @a"#,
            3
        ));
        assert!(!mentions_user(
            r#"<span data-type="role-mention" data-user-id="3">@a</span>"#,
            3
        ));
    }
}
