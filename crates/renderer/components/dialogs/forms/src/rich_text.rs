//! Texts whose translation has elements in it.

use kangentic_i18n::{Piece, pieces};

/// The text inside an element of a translation. A branch or a folder with a tag in its name shows without the tag,
/// as in the original.
pub(crate) fn text_inside(inside: Vec<Piece>) -> String {
    let texts = inside.into_iter().map(|piece| match piece {
        Piece::Text(text) => text,
        Piece::Element { inside, .. } => text_inside(inside),
    });
    texts.collect()
}

/// A text as `<Trans>` of the original shows it. It reads tags after the values are in, so a tag somebody typed is
/// gone too.
#[must_use]
pub fn without_tags(text: &str) -> String {
    text_inside(pieces(text))
}
