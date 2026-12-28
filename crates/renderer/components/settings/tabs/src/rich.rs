//! Texts with an element inside, `<Trans>` of the original.

use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces};

/// Draws a shown text. `part` draws each `<0>words</0>` of it, from the words.
pub(crate) fn with_parts(text: &str, part: impl Fn(String) -> Element) -> Element {
    let drawn = pieces(text).into_iter().map(|piece| match piece {
        Piece::Text(text) => rsx! {
            {text}
        },
        Piece::Element { inside, .. } => part(inside.into_iter().map(words).collect()),
    });
    rsx! {
        {drawn}
    }
}

fn words(piece: Piece) -> String {
    match piece {
        Piece::Text(text) => text,
        Piece::Element { inside, .. } => inside.into_iter().map(words).collect(),
    }
}
