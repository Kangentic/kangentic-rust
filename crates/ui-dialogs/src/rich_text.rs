use kangentic_i18n::Piece;

/// The text inside an element of a translation. A branch or a folder with a tag in its name shows without the tag,
/// as in the original.
pub(crate) fn text_inside(inside: Vec<Piece>) -> String {
    let texts = inside.into_iter().map(|piece| match piece {
        Piece::Text(text) => text,
        Piece::Element { inside, .. } => text_inside(inside),
    });
    texts.collect()
}
