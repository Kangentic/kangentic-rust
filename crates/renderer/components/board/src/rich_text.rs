//! What a text of the original's `<Trans>` shows of a value with tags in it.

use kangentic_i18n::{Piece, pieces};

/// The words of what a tag holds.
pub(crate) fn text_inside(inside: Vec<Piece>) -> String {
    let texts = inside.into_iter().map(|piece| match piece {
        Piece::Text(text) => text,
        Piece::Element { inside, .. } => text_inside(inside),
    });
    texts.collect()
}

/// `<Trans>` fills the values in first and then draws every tag it has no element for as what the tag holds, so a
/// task titled `Fix <b>bold</b>` shows as `Fix bold`. A text of the `t` macro keeps its tags.
pub(crate) fn without_tags(text: &str) -> String {
    text_inside(pieces(text))
}
