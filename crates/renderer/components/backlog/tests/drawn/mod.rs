//! Markup as `pieces` in `fixtures/record/markup.ts` takes it apart.

#[path = "../../../common/tests/pieces/mod.rs"]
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
    pieces::pieces(html).into_iter().map(lower).collect()
}

/// Something on top of the page, or the page itself.
#[derive(Default)]
struct Layer {
    is_dialog: bool,
    /// It fades out, for as long as the clock takes.
    leaves: bool,
    pieces: Vec<String>,
}

/// The same in the order of `drawn` in `examples/original/walk.ts`: what is on no layer, the popovers, then the
/// dialogs. With no browser a layer is drawn where it was written.
#[allow(
    dead_code,
    reason = "each test that has this module takes a part of it"
)]
pub fn by_layer(pieces: Vec<String>) -> Vec<String> {
    let mut layers = vec![Layer::default()];
    // The elements that are open, each with the layer it is on.
    let mut open: Vec<(String, usize)> = Vec::new();
    for mut piece in pieces {
        let on = open.last().map_or(0, |(_, layer)| *layer);
        if let Some(name) = piece.strip_prefix("</") {
            // One that has no end, such as `input`, goes with the one around it.
            let start = open.iter().rposition(|(open, _)| open == name);
            let layer = start.map_or(0, |start| open[start].1);
            open.truncate(start.unwrap_or(0));
            layers[layer].pieces.push(piece);
            continue;
        }
        if !piece.starts_with('<') {
            // Only an element with an end has a text in it, so this is not in the last one without.
            layers[on].pieces.push(piece);
            continue;
        }
        let parts: Vec<&str> = piece.split(" | ").collect();
        let has = |wanted: &str| parts.iter().any(|part| part.starts_with(wanted));
        let (is_dialog, is_popover) = (has("data-base-dialog="), has("data-dismissable-layer="));
        let name = parts[0].trim_start_matches('<').to_owned();
        let mut layer = on;
        if is_dialog || is_popover {
            layer = layers.len();
            layers.push(Layer {
                is_dialog,
                leaves: layers[on].leaves || piece.contains("overlay-popover-out"),
                pieces: Vec::new(),
            });
        }
        if is_popover {
            let kept = parts.iter().filter(|part| !part.starts_with("style="));
            piece = kept.copied().collect::<Vec<_>>().join(" | ");
        }
        layers[layer].pieces.push(piece);
        open.push((name, layer));
    }
    let layers = layers.into_iter().filter(|layer| !layer.leaves);
    let (dialogs, rest): (Vec<_>, Vec<_>) = layers.partition(|layer| layer.is_dialog);
    let all = rest.into_iter().chain(dialogs);
    all.flat_map(|layer| layer.pieces).collect()
}
