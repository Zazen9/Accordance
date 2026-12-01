//! Message HTML: `sanitizeMessageHtml` (`helpers/sanitize-html.ts`) and `isEmptyMessage`
//! (`packages/shared/src/helpers/message-sanitizer.ts`).
//!
//! The reference uses `sanitize-html`; this uses `ammonia` with the same allow-lists:
//! tags, attributes, classes, URL schemes, `script`/`style`/`textarea`/`option`/
//! `noscript` removed with their content, other tags removed keeping their text,
//! headings and list items turned into paragraphs, and image sources limited to this
//! server's `/public` path and jsDelivr. Differences: every link gets
//! `rel="noopener noreferrer"` (the reference adds it only to links with a `target`),
//! and the serializer's escaping can differ in form but not in meaning.

use ammonia::Builder;
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

const ALLOWED_IMAGE_HOSTS: &[&str] = &["cdn.jsdelivr.net"];
const MAX_COMBINING_PER_CHAR: usize = 3;

static ZALGO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)(.)([\x{0300}-\x{036F}\x{0489}\x{1AB0}-\x{1AFF}\x{1DC0}-\x{1DFF}\x{20D0}-\x{20FF}\x{FE20}-\x{FE2F}]+)")
        .unwrap()
});

/// `stripZalgo`: at most three combining marks per character
pub fn strip_zalgo(text: &str) -> String {
    ZALGO
        .replace_all(text, |captures: &regex::Captures| {
            let kept: String = captures[2].chars().take(MAX_COMBINING_PER_CHAR).collect();
            format!("{}{kept}", &captures[1])
        })
        .into_owned()
}

/// `resolveImageSrc`: this server's `/public` files (made relative) and the emoji CDN
fn resolve_image_src(src: &str) -> Option<String> {
    if src.starts_with("/public/") {
        return Some(src.to_owned());
    }

    let (scheme, rest) = src.split_once("://")?;

    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }

    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    if ALLOWED_IMAGE_HOSTS.contains(&host.as_str()) {
        return Some(src.to_owned());
    }

    let path_and_query = path.split('#').next().unwrap_or("");

    if path_and_query.starts_with("/public/") {
        return Some(path_and_query.to_owned());
    }

    None
}

static HEADING_OR_ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<(/?)(?:h[1-6]|li)(\s|/|>)").unwrap());

static SANITIZER: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let mut builder = Builder::empty();

    builder
        .tags(HashSet::from([
            "p", "br", "strong", "em", "code", "pre", "a", "span", "img",
        ]))
        .clean_content_tags(HashSet::from([
            "script", "style", "textarea", "option", "noscript",
        ]))
        .tag_attributes(HashMap::from([
            ("a", HashSet::from(["href", "target"])),
            (
                "span",
                HashSet::from([
                    "data-type",
                    "data-name",
                    "data-user-id",
                    "data-role-id",
                    "data-channel-id",
                ]),
            ),
            (
                "img",
                HashSet::from(["src", "alt", "draggable", "loading", "align"]),
            ),
        ]))
        .allowed_classes(HashMap::from([
            (
                "span",
                HashSet::from([
                    "mention",
                    "role-mention",
                    "channel-reference",
                    "plugin-command",
                    "emoji-image",
                    "hard-break",
                ]),
            ),
            ("img", HashSet::from(["emoji-image"])),
            ("br", HashSet::from(["hard-break"])),
        ]))
        .url_schemes(HashSet::from(["http", "https", "mailto"]))
        .link_rel(Some("noopener noreferrer"))
        .attribute_filter(|element, attribute, value| {
            if element == "img" && attribute == "src" {
                return resolve_image_src(value).map(Into::into);
            }

            Some(value.into())
        });

    builder
});

pub fn sanitize_message_html(html: &str) -> String {
    let input = strip_zalgo(html);
    let input = HEADING_OR_ITEM.replace_all(&input, "<${1}p${2}");

    SANITIZER.clean(&input).to_string()
}

static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^<>]*>").unwrap());
static NBSP_ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)&nbsp;").unwrap());
static IMG_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<img[^<>]*>").unwrap());
static BR_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br[^<>]*>").unwrap());
static MEDIA_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<(img|video|audio|iframe)\b").unwrap());
static SPAN_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<span[^<>]*>").unwrap());
static NON_SEARCH_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<span[^<>]*data-type="(?:emoji|channel-reference)"[^<>]*>[^\r\n\u{2028}\u{2029}]*?</span>|<command\b[^>]*>[^\r\n\u{2028}\u{2029}]*?</command>|<img[^<>]*class="emoji-image"[^<>]*>"#).unwrap()
});

pub fn plain_message_text(html: &str) -> String {
    let cleaned = remove_prose_mirror_artifacts(html);
    strip_to_text(&remove_non_search_text(&cleaned))
}

pub fn remove_non_search_text(html: &str) -> std::borrow::Cow<'_, str> {
    NON_SEARCH_TEXT.replace_all(html, "")
}

fn strip_to_text(html: &str) -> String {
    let text = TAG.replace_all(html, "");
    let text = NBSP_ENTITY.replace_all(&text, " ");

    text.replace('\u{00A0}', " ").trim().to_owned()
}

/// `removeProseMirrorArtifacts`: the editor's separator images and trailing breaks
fn remove_prose_mirror_artifacts(html: &str) -> String {
    let html = IMG_TAG.replace_all(html, |c: &regex::Captures| {
        if c[0].contains("ProseMirror-separator") {
            String::new()
        } else {
            c[0].to_owned()
        }
    });
    let html = BR_TAG.replace_all(&html, |c: &regex::Captures| {
        if c[0].contains("ProseMirror-trailingBreak") {
            String::new()
        } else {
            c[0].to_owned()
        }
    });

    html.into_owned()
}

fn has_channel_reference_element(html: &str) -> bool {
    SPAN_TAG.find_iter(html).any(|tag| {
        tag.as_str()
            .to_ascii_lowercase()
            .contains("data-type=\"channel-reference\"")
    })
}

/// `isEmptyMessage`: no text, no media and no channel reference
pub fn is_empty_message(content: &str) -> bool {
    if content.is_empty() {
        return true;
    }

    let cleaned = remove_prose_mirror_artifacts(content);

    strip_to_text(&cleaned).is_empty()
        && !MEDIA_TAG.is_match(&cleaned)
        && !has_channel_reference_element(&cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_formatting_and_drops_scripts() {
        let out = sanitize_message_html(
            "<p>Hi <strong>there</strong><script>alert(1)</script><b>bold</b></p><img src=x onerror=alert(1)>",
        );

        assert_eq!(out, "<p>Hi <strong>there</strong>bold</p><img>");
    }

    #[test]
    fn turns_headings_into_paragraphs() {
        assert_eq!(
            sanitize_message_html("<h1>Title</h1><li>item</li>"),
            "<p>Title</p><p>item</p>"
        );
    }

    #[test]
    fn limits_image_sources() {
        assert_eq!(
            sanitize_message_html(r#"<img src="https://evil.example/a.png" alt="a">"#),
            r#"<img alt="a">"#
        );
        assert_eq!(
            sanitize_message_html(
                r#"<img src="https://chat.example/public/e.png?x=1" class="emoji-image">"#
            ),
            r#"<img src="/public/e.png?x=1" class="emoji-image">"#
        );
        assert_eq!(
            sanitize_message_html(r#"<img src="https://cdn.jsdelivr.net/e.png">"#),
            r#"<img src="https://cdn.jsdelivr.net/e.png">"#
        );
    }

    #[test]
    fn filters_classes_and_links() {
        assert_eq!(
            sanitize_message_html(
                r#"<span class="mention evil" data-user-id="2" onclick="x">@a</span>"#
            ),
            r#"<span class="mention" data-user-id="2">@a</span>"#
        );
        assert_eq!(
            sanitize_message_html(
                r#"<a href="javascript:alert(1)">x</a><a href="https://a.example" target="_blank">y</a>"#
            ),
            r#"<a rel="noopener noreferrer">x</a><a href="https://a.example" target="_blank" rel="noopener noreferrer">y</a>"#
        );
    }

    #[test]
    fn limits_combining_marks() {
        assert_eq!(
            strip_zalgo("a\u{0301}\u{0302}\u{0303}\u{0304}\u{0305}"),
            "a\u{0301}\u{0302}\u{0303}"
        );
    }

    #[test]
    fn detects_empty_messages() {
        assert!(is_empty_message("<p></p>"));
        assert!(is_empty_message(
            "<p>&nbsp;</p><br class=\"ProseMirror-trailingBreak\">"
        ));
        assert!(!is_empty_message("<p>hi</p>"));
        assert!(!is_empty_message("<p><img src=\"/public/e.png\"></p>"));
        assert!(!is_empty_message(
            "<span data-type=\"channel-reference\" data-channel-id=\"1\"></span>"
        ));
    }
}
