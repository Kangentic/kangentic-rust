//! Finds the images in an issue's text.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use url::Url;

use crate::js::{SPACE, decode_uri_component, length, pattern};

/// An image an issue's text shows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineImage {
    /// Where it is.
    pub url: String,
    /// What the text says it shows.
    pub alt_text: String,
    /// The name to save it under.
    pub filename: String,
}

/// `extractInlineImageUrls`: every image once, those in Markdown first. `now` names an image that has no
/// name of its own.
#[must_use]
pub fn extract_inline_image_urls(markdown: &str, now: i64) -> Vec<InlineImage> {
    static MARKDOWN_IMAGE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"!\[(?<alt>[^\]]*)\]\((?<url>[^)]+)\)"));
    static HTML_IMAGE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r#"<(?i-u:img){SPACE}+[^>]*(?i-u:src)=["'](?<url>[^"']+)["'][^>]*>"#
        ))
    });
    let in_markdown = MARKDOWN_IMAGE
        .captures_iter(markdown)
        .map(|image| (image["url"].to_owned(), image["alt"].to_owned()));
    let in_html = HTML_IMAGE
        .captures_iter(markdown)
        .map(|image| (image["url"].to_owned(), String::new()));
    let mut seen = HashSet::new();
    in_markdown
        .chain(in_html)
        .filter(|(url, _)| {
            (url.starts_with("http://") || url.starts_with("https://")) && seen.insert(url.clone())
        })
        .map(|(url, alt_text)| InlineImage {
            filename: filename(&url, &alt_text, now),
            url,
            alt_text,
        })
        .collect()
}

fn filename(url: &str, alt_text: &str, now: i64) -> String {
    static HAS_EXTENSION: LazyLock<Regex> = LazyLock::new(|| pattern(r"\.[A-Za-z0-9_]{2,5}$"));
    let own_name = Url::parse(url).ok().and_then(|url| {
        let last = url.path().split('/').rfind(|segment| !segment.is_empty())?;
        HAS_EXTENSION
            .is_match(last)
            .then(|| decode_uri_component(last))?
    });
    if let Some(name) = own_name {
        return name;
    }
    if alt_text.is_empty() || length(alt_text) >= 80 {
        return format!("image_{now}.png");
    }
    let mut name = String::with_capacity(alt_text.len() + 4);
    for character in alt_text.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            name.push(character);
        } else {
            // The original replaces each half of an emoji.
            name.extend(std::iter::repeat_n('_', character.len_utf16()));
        }
    }
    name.push_str(".png");
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_images_as_the_original_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "inline-images") {
            // The recording holds the clock at 2026-01-01T00:00:00.000Z.
            let found = extract_inline_image_urls(&case.argument::<String>(0), 1_767_225_600_000);
            case.assert_returns(&found);
        }
    }
}
