//! The comparison of two pictures, against recordings of the original's worker on made-up pictures.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kangentic_port_fixtures::load;
use kangentic_ui_changes::pixel_diff_canvas::pixel_diff_canvas;
use kangentic_ui_changes::pixel_diff_worker::{Comparison, Picture};
use serde_json::json;

/// Its size, and its bytes in base64.
type Recorded = (usize, usize, String);

/// The picture as the canvas of a comparison holds it: from the top left, with nothing beside it.
#[expect(
    clippy::unwrap_used,
    reason = "a recording that does not read fails its test"
)]
fn on_canvas((width, height, bytes): &Recorded, canvas: (usize, usize)) -> Picture {
    let bytes = STANDARD.decode(bytes).unwrap();
    let mut pixels = vec![0; canvas.0 * canvas.1 * 4];
    for (row, line) in bytes.chunks_exact(width * 4).enumerate() {
        let start = row * canvas.0 * 4;
        pixels[start..start + line.len()].copy_from_slice(line);
    }
    Picture {
        size: (*width, *height),
        pixels,
    }
}

#[test]
fn compares_two_pictures_at_one_size() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "pixel-diff-canvas") {
        case.assert_returns(&pixel_diff_canvas(
            case.argument(0),
            case.argument(1),
            case.argument(2),
        ));
    }
}

#[test]
fn marks_the_pixels_that_differ() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "pixel-diff") {
        let (before, after): (Recorded, Recorded) = (case.argument(0), case.argument(1));
        let color: [u8; 3] = case.argument(2);
        let (width, height) = (before.0.max(after.0), before.1.max(after.1));
        let canvas = (width, height);
        let mut comparison = Comparison::new(
            on_canvas(&before, canvas),
            on_canvas(&after, canvas),
            canvas,
            color,
        )
        .unwrap();
        let mut rows = 0;
        while comparison.step() {
            rows += 1;
        }
        assert_eq!(rows, height);
        let marked = [color[0], color[1], color[2], 255];
        let shown = |pixel: &[u8]| match pixel {
            _ if pixel == marked => '#',
            [0, 0, 0, 0] => '.',
            _ => '?',
        };
        let mask: Vec<String> = comparison
            .mask()
            .chunks_exact(width * 4)
            .map(|row| row.chunks_exact(4).map(shown).collect())
            .collect();
        case.assert_returns(&json!({
            "id": 1, "ok": true, "changedPixels": comparison.changed_pixels(), "totalPixels": width * height, "mask": mask,
        }));
    }
}
