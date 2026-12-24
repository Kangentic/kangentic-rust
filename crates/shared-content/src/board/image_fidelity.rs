//! `src/shared/board/image-fidelity.ts`: how far a pasted picture shrinks before an agent gets it.

use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use crate::js;

/// The longest side, in pixels, a picture keeps.
pub const IMAGE_LONG_EDGE_CAP: f64 = 2000.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ImageDimensions {
    pub width: Number,
    pub height: Number,
}

/// The size to shrink a picture to, or `None` when it fits already or has no size.
#[must_use]
pub fn resize_target(width: f64, height: f64, long_edge: f64) -> Option<ImageDimensions> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let current_long_edge = js::max(width, height);
    if current_long_edge <= long_edge {
        return None;
    }
    let scale = long_edge / current_long_edge;
    let scaled = |side: f64| Number::new(js::max(1.0, js::round(side * scale)));
    Some(ImageDimensions {
        width: scaled(width),
        height: scaled(height),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn shrinks_to_the_long_edge() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "resize-target") {
            let long_edge: Option<f64> = case.argument(2);
            case.assert_returns(&resize_target(
                case.argument(0),
                case.argument(1),
                long_edge.unwrap_or(IMAGE_LONG_EDGE_CAP),
            ));
        }
        assert_eq!(resize_target(f64::NAN, 10.0, 5.0), None);
        assert_eq!(resize_target(10.0, f64::INFINITY, 5.0), None);
    }
}
