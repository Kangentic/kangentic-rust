//! Dragging the edge of a panel that folds away when it gets too narrow.

use serde::{Deserialize, Serialize};

use crate::js;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoldingEdgeDrag {
    /// The width the pointer asks for.
    pub raw: f64,
    pub min_width: f64,
    pub max_width: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FoldingEdgeStep {
    pub collapsed: bool,
    pub width: f64,
}

/// The panel folds once the pointer is past this share of its minimum width.
pub const FOLD_LINE_SHARE_OF_MINIMUM: f64 = 0.5;

/// The panel's width in whole pixels, or folded.
#[must_use]
pub fn resolve_folding_edge_drag(drag: FoldingEdgeDrag) -> FoldingEdgeStep {
    if drag.raw < drag.min_width * FOLD_LINE_SHARE_OF_MINIMUM {
        return FoldingEdgeStep {
            collapsed: true,
            width: drag.min_width,
        };
    }
    FoldingEdgeStep {
        collapsed: false,
        // The minimum wins over a maximum below it.
        width: js::round(js::max(drag.min_width, js::min(drag.max_width, drag.raw))),
    }
}
