//! Markup as `pieces` in `fixtures/record/markup.ts` takes it apart.

#[path = "../../../ui-common/tests/pieces/mod.rs"]
mod pieces;

/// The tags and texts. HTML reads `viewBox` and `viewbox` alike, and React and Dioxus do not write the same one,
/// so every name of an attribute is in lower case.
pub fn drawn(html: &str) -> Vec<String> {
    let lower = |piece: String| {
        let attributes = piece.split(" | ").map(|part| match part.split_once('=') {
            Some((name, value)) if piece.starts_with('<') => format!("{}={value}", name.to_lowercase()),
            _ => part.to_owned(),
        });
        attributes.collect::<Vec<_>>().join(" | ")
    };
    pieces::pieces(html).into_iter().map(lower).collect()
}
