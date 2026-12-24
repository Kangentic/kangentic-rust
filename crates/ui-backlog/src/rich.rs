//! Texts with something inside, `<Trans>` of the original.

use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces};

/// Draws a shown text with each `<0>words</0>` of it in the full text color.
pub fn with_bright_words(text: &str) -> Element {
    let draw = |piece: Piece| match piece {
        Piece::Text(text) => rsx! {
            {text}
        },
        Piece::Element { inside, .. } => {
            let words = inside.into_iter().map(plain).collect::<String>();
            rsx! {
                span { class: "text-fg", {words} }
            }
        }
    };
    let drawn = pieces(text).into_iter().map(draw);
    rsx! {
        {drawn}
    }
}

fn plain(piece: Piece) -> String {
    match piece {
        Piece::Text(text) => text,
        Piece::Element { inside, .. } => inside.into_iter().map(plain).collect(),
    }
}
