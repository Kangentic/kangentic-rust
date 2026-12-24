use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces};

/// A text whose `<0>` is bold. A tag that a name in the text brought along is left out, as Lingui does.
pub(crate) fn with_strong(text: &str) -> Element {
    draw(&pieces(text))
}

fn draw(pieces: &[Piece]) -> Element {
    rsx! {
        for piece in pieces {
            match piece {
                Piece::Text(text) => rsx! { {text.clone()} },
                Piece::Element { name, inside } if name == "0" => rsx! {
                    strong { {draw(inside)} }
                },
                Piece::Element { inside, .. } => draw(inside),
            }
        }
    }
}
