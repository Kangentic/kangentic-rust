//! Turns the HTML a service sends into Markdown.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::js::{SPACE, pattern, trim};

/// A pattern of the original. `{name}` is a tag or an attribute in any case, `{any}` is `[\s\S]`.
///
/// The case is ignored for ASCII only, because without its `u` flag JavaScript does not take `ſ` for `s`.
fn html(source: &str) -> Regex {
    let source = source.replace("{any}", "(?s:.)");
    let mut written = String::new();
    let mut rest = source.as_str();
    while let Some((before, name_and_rest)) = rest.split_once('{') {
        let (name, after) = name_and_rest.split_once('}').unwrap_or((name_and_rest, ""));
        let _ = write!(written, "{before}(?i-u:{name})");
        rest = after;
    }
    written.push_str(rest);
    pattern(&written.replace(r"\s", SPACE))
}

macro_rules! html {
    ($source:expr) => {{
        static PATTERN: LazyLock<Regex> = LazyLock::new(|| html($source));
        &*PATTERN
    }};
}

/// Takes tags out until none is left, because taking one out can make another.
fn strip_tags(html: &str) -> String {
    let mut current = html.to_owned();
    while let Cow::Owned(stripped) = html!("<[^>]+>").replace_all(&current, "") {
        current = stripped;
    }
    current
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "nbsp" => " ",
        // The original looks the name up in a plain object, which has this one from JavaScript itself.
        "constructor" => "function Object() { [native code] }",
        _ => return None,
    })
}

/// Decodes each entity one level, so `&amp;lt;` stays `&lt;`.
fn decode_entities(text: &str) -> String {
    // In UTF-16, because two entities can be the halves of one emoji.
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut end = 0;
    let entities = html!("(&(?:([a-zA-Z]+)|#([0-9]+)|#[xX]([0-9a-fA-F]+));)");
    for (at, [whole, inner]) in entities.captures_iter(text).filter_map(|entity| {
        let whole = entity.get(1)?;
        let inner = whole.as_str().trim_start_matches('&').trim_end_matches(';');
        Some((whole.start(), [whole.as_str(), inner]))
    }) {
        units.extend(text[end..at].encode_utf16());
        end = at + whole.len();
        if !inner.starts_with('#') {
            units.extend(named_entity(inner).unwrap_or(whole).encode_utf16());
            continue;
        }
        let digits = &inner[1..];
        let code_point = match digits.strip_prefix(['x', 'X']) {
            Some(digits) => u32::from_str_radix(digits, 16),
            None => digits.parse(),
        };
        match code_point
            .ok()
            .filter(|code_point| *code_point <= 0x10_FFFF)
        {
            None => units.extend(whole.encode_utf16()),
            Some(code_point) => match char::from_u32(code_point) {
                Some(character) => units.extend_from_slice(character.encode_utf16(&mut [0; 2])),
                // Half an emoji fits in one unit.
                None => units.extend(u16::try_from(code_point)),
            },
        }
    }
    units.extend(text[end..].encode_utf16());
    String::from_utf16_lossy(&units)
}

/// `convertHtmlToMarkdown`
///
/// The original works on the text with patterns, not on parsed HTML, and so does this. A tag whose name
/// only starts like another is taken for it: `<body>` counts as `<b>`, and `<iframe>` as `<i>`.
#[must_use]
pub fn convert_html_to_markdown(html: &str) -> String {
    let result = html!(r"<{br}\s*/?>").replace_all(html, "\n");
    let mut result = html!(r"<{hr}\s*/?>")
        .replace_all(&result, "\n\n---\n\n")
        .into_owned();
    for (level, heading) in HEADINGS.iter().enumerate() {
        let replaced = heading.replace_all(&result, |found: &Captures<'_>| {
            format!(
                "{} {}\n\n",
                "#".repeat(level + 1),
                trim(&strip_tags(&found[1]))
            )
        });
        result = replaced.into_owned();
    }
    let result = html!("<{pre}[^>]*><{code}[^>]*>({any}*?)</{code}></{pre}>")
        .replace_all(&result, |found: &Captures<'_>| {
            format!("\n```\n{}\n```\n", decode_entities(&found[1]))
        });
    let result = html!("<{pre}[^>]*>({any}*?)</{pre}>")
        .replace_all(&result, |found: &Captures<'_>| {
            format!("\n```\n{}\n```\n", decode_entities(&strip_tags(&found[1])))
        });
    let result = html!("<{code}[^>]*>({any}*?)</{code}>")
        .replace_all(&result, |found: &Captures<'_>| {
            format!("`{}`", decode_entities(&found[1]))
        });
    let result = html!("<{strong|b}[^>]*>({any}*?)</{strong|b}>").replace_all(&result, "**${1}**");
    let result = html!("<{em|i}[^>]*>({any}*?)</{em|i}>").replace_all(&result, "*${1}*");
    let result = html!(r#"<{a}\s+[^>]*{href}=["']([^"']+)["'][^>]*>({any}*?)</{a}>"#)
        .replace_all(&result, "[${2}](${1})");
    let result =
        html!(r#"<{img}\s+[^>]*{src}=["']([^"']+)["'][^>]*{alt}=["']([^"']*?)["'][^>]*/?>"#)
            .replace_all(&result, "![${2}](${1})");
    let result =
        html!(r#"<{img}\s+[^>]*{src}=["']([^"']+)["'][^>]*/?>"#).replace_all(&result, "![](${1})");
    let result = html!("<{ul}[^>]*>({any}*?)</{ul}>")
        .replace_all(&result, |found: &Captures<'_>| {
            list_items(&found[1], |_| "-".to_owned())
        });
    let result = html!("<{ol}[^>]*>({any}*?)</{ol}>")
        .replace_all(&result, |found: &Captures<'_>| {
            list_items(&found[1], |number| format!("{number}."))
        });
    let result = html!("<{p}[^>]*>({any}*?)</{p}>").replace_all(&result, "${1}\n\n");
    let result = html!("<{div}[^>]*>({any}*?)</{div}>").replace_all(&result, "${1}\n");
    let result = decode_entities(&strip_tags(&result));
    let result = html!("\n\n\n+").replace_all(&result, "\n\n");
    trim(&result).to_owned()
}

static HEADINGS: LazyLock<[Regex; 6]> = LazyLock::new(|| {
    [1, 2, 3, 4, 5, 6].map(|level| html(&format!("<{{h{level}}}[^>]*>({{any}}*?)</{{h{level}}}>")))
});

fn list_items(list: &str, mark: impl Fn(usize) -> String) -> String {
    let mut number = 0;
    html!("<{li}[^>]*>({any}*?)</{li}>")
        .replace_all(list, |found: &Captures<'_>| {
            number += 1;
            format!("{} {}\n", mark(number), trim(&strip_tags(&found[1])))
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_as_the_original_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "html-to-markdown") {
            case.assert_returns(&convert_html_to_markdown(&case.argument::<String>(0)));
        }
    }
}
