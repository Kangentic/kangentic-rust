//! Markup as `pieces` in `fixtures/record/pieces.ts` takes it apart.

#[path = "../../../../common/tests/pieces/mod.rs"]
mod pieces;

/// The tags and texts. HTML reads `viewBox` and `viewbox` alike, and React and Dioxus do not write the same one,
/// so every name of an attribute is in lower case.
pub fn drawn(html: &str) -> Vec<String> {
    let lower = |piece: String| {
        let attributes = piece.split(" | ").map(|part| match part.split_once('=') {
            Some((name, value)) if piece.starts_with('<') => {
                format!("{}={value}", name.to_lowercase())
            }
            _ => part.to_owned(),
        });
        attributes.collect::<Vec<_>>().join(" | ")
    };
    let pieces = pieces::pieces(html).into_iter().map(lower);
    pieces.flat_map(with_its_text).collect()
}

/// React writes what is in a `textarea` as its text, and Dioxus as its `value`. A page shows both alike.
fn with_its_text(piece: String) -> Vec<String> {
    match piece.split_once(" | value=") {
        Some((field, value)) if field.starts_with("<textarea") => {
            let text = (!value.is_empty()).then(|| value.to_owned());
            std::iter::once(field.to_owned()).chain(text).collect()
        }
        _ => vec![piece],
    }
}
