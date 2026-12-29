//! Texts with a link, a button or bold words inside, which is what `<Trans>` is in the original.

/// A piece of a shown text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// `<0>inside</0>`, or `<0/>` with nothing inside. The screen draws its own
    /// element here. For a name it has no element for, it draws `inside` in its place, as Lingui does.
    Element {
        name: String,
        inside: Vec<Piece>,
    },
}

/// How many tags inside each other are read. What lies deeper stays text, so that no title a user pastes can use up the
/// stack.
const DEEPEST: usize = 64;

/// Splits a shown text at its tags, as `@lingui/react` does. A tag that is never closed, such as the
/// `<task>` in a command line, stays text.
///
/// Lingui fills the values in first, so a value that holds `<0>` counts as a tag. That is also how
/// an element goes in a placeholder: give it the text `<1/>`. It also means a task titled `<b>hi</b>`
/// gives an element named `b`, which no screen has. Draw what is inside it, `hi`.
#[must_use]
pub fn pieces(text: &str) -> Vec<Piece> {
    pieces_within(text, DEEPEST)
}

fn pieces_within(text: &str, depth: usize) -> Vec<Piece> {
    if depth == 0 {
        return vec![Piece::Text(text.to_owned())];
    }
    let mut found = Vec::new();
    let mut plain = 0;
    let mut from = 0;
    while let Some(open) = text[from..].find('<').map(|at| from + at) {
        let Some((name, inside, end)) = element(&text[open..]) else {
            from = open + 1;
            continue;
        };
        if plain < open {
            found.push(Piece::Text(text[plain..open].to_owned()));
        }
        found.push(Piece::Element {
            name: name.to_owned(),
            inside: pieces_within(inside, depth - 1),
        });
        from = open + end;
        plain = from;
    }
    if plain < text.len() {
        found.push(Piece::Text(text[plain..].to_owned()));
    }
    found
}

/// The element `text` begins with: its name, what is inside, and where it ends.
fn element(text: &str) -> Option<(&str, &str, usize)> {
    let after_open = &text[1..];
    let is_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    let name_end = after_open
        .find(|character: char| !is_word(character) && !matches!(character, '.' | '-'))?;
    let (name, rest) = after_open.split_at(name_end);
    if !name.starts_with(is_word) || !name.ends_with(is_word) {
        return None;
    }
    if rest.starts_with("/>") {
        return Some((name, "", 1 + name_end + 2));
    }
    let inside = rest.strip_prefix('>')?;
    let close = format!("</{name}>");
    let length = inside.find(&close)?;
    Some((
        name,
        &inside[..length],
        1 + name_end + 1 + length + close.len(),
    ))
}
