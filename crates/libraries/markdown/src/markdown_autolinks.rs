//! The addresses in a text that the reader of Markdown left as text: `transformGfmAutolinkLiterals` of
//! `mdast-util-gfm-autolink-literal`. It links more than the reader does, such as `"https://a.example"`.
//!
//! One pass in front is not from there. The reader of the original links a host with no full stop, and comrak leaves some
//! of these, such as `HTTPS://BOX/a` and `http://localhost_`.

use std::sync::LazyLock;

use regex::{Captures, Regex};

/// A piece of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    Text(String),
    Link { url: String, shown: String },
}

/// The last argument says whether a bracket is open before what was found. Outside of one the reader of the original has
/// linked the mail address behind `mailto:` and `xmpp:` by itself, before this looks for them with their protocol.
type Replace = fn(text: &str, found: &Captures<'_>, in_bracket: bool) -> Option<Vec<Piece>>;

static PLAIN_HOST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"([hH][tT][tT][pP][sS]?://)([^\t\n\r <]+)"));
static URL: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"([hH][tT][tT][pP][sS]?://|[wW][wW][wW])([0-9A-Za-z_-]*\.[0-9A-Za-z_.-]*)([^\t\n\r ]*)",
    )
});
static XMPP: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"xmpp:([0-9A-Za-z_+.-]+)@([0-9A-Za-z_-]+(?:\.[0-9A-Za-z_-]+)+)(/[0-9A-Za-z_/.-]*)?")
});
static MAILTO: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"mailto:([0-9A-Za-z_+.-]+)@([0-9A-Za-z_-]+(?:\.[0-9A-Za-z_-]+)+)"));
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"([0-9A-Za-z_+.-]+)@([0-9A-Za-z_-]+(?:\.[0-9A-Za-z_-]+)+)"));
static PUNCTUATION: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[\p{P}\p{S}]"));

fn pattern(source: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "the patterns are constants, and the tests use every one"
    )]
    Regex::new(source).expect("a pattern in the source is valid")
}

/// The text in pieces, with each address in it as a link. `open_brackets` are open before the text.
///
/// A pattern takes some milliseconds to make in a page, and most texts have no address. So one is made only for a text
/// that holds what each of its finds has in it.
pub(crate) fn link_addresses(text: &str, open_brackets: usize) -> Vec<Piece> {
    let has_protocol = text.contains("://");
    let has_mail = text.contains('@');
    let passes: [(bool, &LazyLock<Regex>, Replace); 5] = [
        (has_protocol, &PLAIN_HOST, find_plain_host),
        (has_protocol || has_www(text), &URL, find_url),
        (has_mail && text.contains("xmpp:"), &XMPP, find_xmpp),
        (has_mail && text.contains("mailto:"), &MAILTO, find_mailto),
        (has_mail, &EMAIL, find_email),
    ];
    let passes = passes.into_iter().filter(|(can_find, ..)| *can_find);
    link_with(
        text,
        open_brackets,
        passes.map(|(_, regex, replace)| (&**regex, replace)),
    )
}

/// Whether the text has a "www", large letters or small ones.
fn has_www(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes
        .windows(3)
        .any(|three| three.eq_ignore_ascii_case(b"www"))
}

fn link_with<'regex>(
    text: &str,
    open_brackets: usize,
    passes: impl IntoIterator<Item = (&'regex Regex, Replace)>,
) -> Vec<Piece> {
    let mut pieces = vec![Piece::Text(text.to_owned())];
    for (regex, replace) in passes {
        let mut open = open_brackets;
        let split = |piece| {
            let brackets_before = open;
            let (Piece::Text(shown) | Piece::Link { shown, .. }) = &piece;
            open = still_open(open, shown);
            match piece {
                Piece::Text(text) => find_and_replace(text, regex, replace, brackets_before),
                link @ Piece::Link { .. } => vec![link],
            }
        };
        pieces = pieces.into_iter().flat_map(split).collect();
    }
    pieces
}

/// `findAndReplace` for one text.
fn find_and_replace(
    text: String,
    regex: &Regex,
    replace: Replace,
    brackets_before: usize,
) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let (mut start, mut from) = (0, 0);
    let (mut open, mut counted) = (brackets_before, 0);
    while let Some(found) = regex.captures_at(&text, from) {
        let Some(whole) = found.get(0) else { break };
        open = still_open(open, &text[counted..whole.start()]);
        counted = whole.start();
        if let Some(replaced) = replace(&text, &found, open > 0) {
            add(
                &mut pieces,
                Piece::Text(text[start..whole.start()].to_owned()),
            );
            let taken: usize = replaced.iter().map(Piece::shown_length).sum();
            for piece in replaced {
                add(&mut pieces, piece);
            }
            // An address of XMPP can end before what its pattern found.
            start = whole.start() + taken;
            from = start;
        } else {
            // Every pattern starts with a character of one byte.
            from = whole.start() + 1;
        }
    }
    if start == 0 {
        return vec![Piece::Text(text)];
    }
    add(&mut pieces, Piece::Text(text[start..].to_owned()));
    pieces
}

fn add(pieces: &mut Vec<Piece>, piece: Piece) {
    match (pieces.last_mut(), piece) {
        (_, Piece::Text(more)) if more.is_empty() => {}
        (Some(Piece::Text(text)), Piece::Text(more)) => text.push_str(&more),
        (_, piece) => pieces.push(piece),
    }
}

impl Piece {
    fn shown_length(&self) -> usize {
        match self {
            Piece::Text(shown) | Piece::Link { shown, .. } => shown.len(),
        }
    }
}

fn group<'text>(found: &Captures<'text>, index: usize) -> &'text str {
    found.get(index).map_or("", |group| group.as_str())
}

/// The text before what was found.
fn before<'text>(text: &'text str, found: &Captures<'_>) -> &'text str {
    &text[..found.get(0).map_or(0, |whole| whole.start())]
}

/// `tokenizeProtocolAutolink` of `micromark-extension-gfm-autolink-literal`, for a host without a full stop.
fn find_plain_host(text: &str, found: &Captures<'_>, in_bracket: bool) -> Option<Vec<Piece>> {
    let (protocol, rest) = (group(found, 1), group(found, 2));
    let mut address = rest;
    loop {
        let (shorter, _) = split_url(address.trim_end_matches(['*', '_', '~']));
        if shorter.len() == address.len() {
            break;
        }
        address = &rest[..shorter.len()];
    }
    let after_host = address.trim_start_matches(|character| {
        character == '-' || !(is_space(character) || is_punctuation(character))
    });
    let is_host = !address.starts_with('-')
        && after_host.len() < address.len()
        && !after_host.starts_with(['.', '_']);
    let follows_letter =
        before(text, found).ends_with(|previous: char| previous.is_ascii_alphabetic());
    if !is_host || in_bracket || follows_letter {
        return None;
    }
    let shown = format!("{protocol}{address}");
    let trail = rest[address.len()..].to_owned();
    Some(vec![
        Piece::Link {
            url: shown.clone(),
            shown,
        },
        Piece::Text(trail),
    ])
}

fn find_url(text: &str, found: &Captures<'_>, _in_bracket: bool) -> Option<Vec<Piece>> {
    let (protocol, domain, path) = (group(found, 1), group(found, 2), group(found, 3));
    let previous = before(text, found).chars().next_back();
    let is_www = !protocol.ends_with('/');
    let is_apart = previous.is_none_or(|previous| is_space(previous) || is_punctuation(previous));
    if !is_apart || (is_www && !domain.starts_with('.')) {
        return None;
    }
    let (prefix, protocol, domain) = if is_www {
        ("http://", "", format!("{protocol}{domain}"))
    } else {
        ("", protocol, domain.to_owned())
    };
    if domain.starts_with(['-', '_', '.']) || !is_correct_domain(&domain) {
        return None;
    }
    let (address, trail) = split_url(&format!("{domain}{path}"));
    let shown = format!("{protocol}{address}");
    let url = format!("{prefix}{shown}");
    Some(vec![Piece::Link { url, shown }, Piece::Text(trail)])
}

fn find_xmpp(text: &str, found: &Captures<'_>, in_bracket: bool) -> Option<Vec<Piece>> {
    let (name, label) = (group(found, 1), group(found, 2));
    // The pattern takes a full stop only in front of a letter or digit.
    let resource = group(found, 3);
    let ends = resource.char_indices().find(|(index, character)| {
        *character == '.'
            && !resource[index + 1..].starts_with(|next: char| next.is_ascii_alphanumeric())
    });
    let resource = &resource[..ends.map_or(resource.len(), |(index, _)| index)];
    let shown = format!("xmpp:{name}@{label}{resource}");
    let after = &text[before(text, found).len() + shown.len()..];
    let is_resource = resource.is_empty()
        || (resource.ends_with(|end: char| end.is_ascii_alphabetic()) && !after.starts_with('@'));
    let before = before(text, found);
    if !in_bracket || follows_name(before, true) || !is_label(label) || !is_resource {
        return None;
    }
    Some(vec![Piece::Link {
        url: shown.clone(),
        shown,
    }])
}

fn find_mailto(text: &str, found: &Captures<'_>, in_bracket: bool) -> Option<Vec<Piece>> {
    let (name, label) = (group(found, 1), group(found, 2));
    let before = before(text, found);
    if !in_bracket || follows_name(before, true) || !is_label(label) {
        return None;
    }
    let shown = format!("mailto:{name}@{label}");
    Some(vec![Piece::Link {
        url: shown.clone(),
        shown,
    }])
}

fn find_email(text: &str, found: &Captures<'_>, in_bracket: bool) -> Option<Vec<Piece>> {
    let (name, label) = (group(found, 1), group(found, 2));
    let before = before(text, found);
    let follows_protocol = in_bracket
        && ["mailto:", "xmpp:"].iter().any(|protocol| {
            before.strip_suffix(protocol).is_some_and(|before| {
                !before
                    .ends_with(|previous: char| previous == '@' || previous.is_ascii_alphanumeric())
            })
        });
    if follows_name(before, false) || follows_protocol || !is_label(label) {
        return None;
    }
    let shown = format!("{name}@{label}");
    Some(vec![Piece::Link {
        url: format!("mailto:{shown}"),
        shown,
    }])
}

/// How many brackets are open behind the text, with `open` of them before it. One that closes none counts for nothing.
pub(crate) fn still_open(open: usize, text: &str) -> usize {
    text.chars().fold(open, |open, character| match character {
        '[' => open + 1,
        ']' => open.saturating_sub(1),
        _ => open,
    })
}

/// Whether a character that can be part of a name stands in front.
fn follows_name(before: &str, or_at: bool) -> bool {
    before.ends_with(|previous: char| {
        previous.is_ascii_alphanumeric()
            || matches!(previous, '_' | '+' | '-' | '.')
            || (or_at && previous == '@')
    })
}

fn is_label(label: &str) -> bool {
    !label.ends_with(|end: char| end.is_ascii_digit() || end == '-' || end == '_')
}

/// Neither of the last two parts may have an underscore, or have no letter or digit.
fn is_correct_domain(domain: &str) -> bool {
    let is_correct = |part: &str| {
        part.is_empty()
            || (!part.contains('_') && part.contains(|c: char| c.is_ascii_alphanumeric()))
    };
    domain.contains('.') && domain.rsplit('.').take(2).all(is_correct)
}

/// Takes the punctuation off the end of an address, but not a bracket that closes one in it.
fn split_url(url: &str) -> (String, String) {
    const TRAIL: [char; 14] = [
        '!', '"', '&', '\'', ')', ',', '.', ':', ';', '<', '>', '?', ']', '}',
    ];
    let (mut address, mut trail) = url.split_at(url.trim_end_matches(TRAIL).len());
    while let Some(index) = trail.find(')')
        && address.matches('(').count() > address.matches(')').count()
    {
        (address, trail) = url.split_at(address.len() + index + 1);
    }
    (address.to_owned(), trail.to_owned())
}

/// `unicodeWhitespace`
pub(crate) fn is_space(character: char) -> bool {
    character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
}

/// `unicodePunctuation`. The original looks at half of an emoji, which is none.
pub(crate) fn is_punctuation(character: char) -> bool {
    let mut buffer = [0; 4];
    character.len_utf16() == 1 && PUNCTUATION.is_match(character.encode_utf8(&mut buffer))
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// With every pattern, whatever the text holds.
    fn link_with_all(text: &str, open_brackets: usize) -> Vec<Piece> {
        let passes: [(&Regex, Replace); 5] = [
            (&PLAIN_HOST, find_plain_host),
            (&URL, find_url),
            (&XMPP, find_xmpp),
            (&MAILTO, find_mailto),
            (&EMAIL, find_email),
        ];
        link_with(text, open_brackets, passes)
    }

    #[test]
    fn each_pattern_is_used_when_its_address_is_there() {
        for (text, url) in [
            ("see HTTP://box/a", "HTTP://box/a"),
            ("see \"https://a.example\"", "https://a.example"),
            ("see (WwW.a.example)", "http://WwW.a.example"),
            ("[xmpp:a@b.example/c", "xmpp:a@b.example/c"),
            ("[mailto:a@b.example", "mailto:a@b.example"),
            ("see a@b.example", "mailto:a@b.example"),
        ] {
            let pieces = link_addresses(text, 0);
            let found = pieces.iter().find_map(|piece| match piece {
                Piece::Link { url, .. } => Some(url.as_str()),
                Piece::Text(_) => None,
            });
            assert_eq!(found, Some(url), "{text}");
        }
    }

    proptest! {
        #[test]
        fn a_pattern_left_out_would_have_found_nothing(
            parts in proptest::collection::vec(
                prop_oneof![
                    Just("http://"), Just("HTTPS://"), Just("://"), Just("www."), Just("wWw"), Just("ww"),
                    Just("xmpp:"), Just("mailto:"), Just("Mailto:"), Just("@"), Just("."), Just("a.example"),
                    Just("box"), Just("b1"), Just("["), Just("]"), Just("("), Just(")"), Just(" "), Just("_"),
                    Just("/c"), Just("\u{e9}"), Just("\n"),
                ],
                0..12,
            ),
            open_brackets in 0_usize..2,
        ) {
            let text = parts.concat();
            prop_assert_eq!(link_addresses(&text, open_brackets), link_with_all(&text, open_brackets));
        }
    }
}
