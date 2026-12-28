use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces};

/// A text whose `<0>` is bold. A tag that a name in the text brought along is left out, as Lingui does.
pub(crate) fn with_strong(text: &str) -> Element {
    draw(&pieces(text))
}

/// A text as `<Trans>` of the original shows it. A tag that somebody typed is gone too.
pub(crate) fn without_tags(text: &str) -> String {
    text_in(&pieces(text))
}

fn text_in(pieces: &[Piece]) -> String {
    let texts = pieces.iter().map(|piece| match piece {
        Piece::Text(text) => text.clone(),
        Piece::Element { inside, .. } => text_in(inside),
    });
    texts.collect()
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
