use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces};

/// A text whose `<0>` is bold. A tag that a name in the text brought along is left out, as Lingui does.
pub(crate) fn with_strong(text: &str) -> Element {
    with_tag(text, |inside| rsx! { strong { {inside} } })
}

/// The same, with `<0>` drawn by `tag`.
pub(crate) fn with_tag(text: &str, tag: fn(Element) -> Element) -> Element {
    draw(&pieces(text), tag)
}

fn draw(pieces: &[Piece], tag: fn(Element) -> Element) -> Element {
    rsx! {
        for piece in pieces {
            match piece {
                Piece::Text(text) => rsx! { {text.clone()} },
                Piece::Element { name, inside } if name == "0" => tag(draw(inside, tag)),
                Piece::Element { inside, .. } => draw(inside, tag),
            }
        }
    }
}
