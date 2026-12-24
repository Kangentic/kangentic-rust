//! How wide each column of the board is.

use kangentic_shared_types::{ColumnWidth, Number};
use serde::{Deserialize, Serialize};

/// Whether a column shares the row, is as narrow as its header, or is a strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaneShape {
    Shared,
    Shrunk,
    Collapsed,
}

impl LaneShape {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Shrunk => "shrunk",
            Self::Collapsed => "collapsed",
        }
    }
}

pub const COLLAPSED_LANE_WIDTH_PX: f64 = 40.0;
pub const LANE_WIDTH_MOTION_MS: f64 = 200.0;
pub const LANE_WIDTH_MOTION_EASING: &str = "cubic-bezier(0.4, 0, 0.2, 1)";

const NARROW_PX: f64 = 240.0;
const DEFAULT_PX: f64 = 288.0;
const WIDE_PX: f64 = 384.0;
/// The least a column of a filled board gets.
pub const FILL_FLOOR_PX: f64 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneWidthRange {
    pub min_px: f64,
    /// `None` for no limit.
    pub max_px: Option<f64>,
}

#[must_use]
pub fn lane_width_range(column_width: ColumnWidth) -> LaneWidthRange {
    let fixed = |width| LaneWidthRange {
        min_px: width,
        max_px: Some(width),
    };
    match column_width {
        ColumnWidth::Narrow => fixed(NARROW_PX),
        ColumnWidth::Default => fixed(DEFAULT_PX),
        ColumnWidth::Wide => fixed(WIDE_PX),
        ColumnWidth::Fill => LaneWidthRange {
            min_px: FILL_FLOOR_PX,
            max_px: None,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneShapeInput {
    pub collapsed: bool,
    pub occupied: bool,
    pub is_done: bool,
    pub shrink_empty: bool,
}

#[must_use]
pub fn lane_shape(input: LaneShapeInput) -> LaneShape {
    if input.collapsed {
        LaneShape::Collapsed
    } else if input.shrink_empty && !input.occupied && !input.is_done {
        LaneShape::Shrunk
    } else {
        LaneShape::Shared
    }
}

/// The styles of a column that say its width.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneFlexStyle {
    pub flex: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_width: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_width: Option<String>,
}

pub const SHRUNK_LANE_WIDTH_PROPERTY: &str = "--lane-shrunk-width";
pub const LANE_HEADER_ATTRIBUTE: &str = "data-lane-header";
pub const LANE_COUNT_ATTRIBUTE: &str = "data-lane-count";

fn px(length: f64) -> String {
    format!("{}px", Number::new(length))
}

#[must_use]
pub fn lane_flex_style(shape: LaneShape, range: LaneWidthRange) -> LaneFlexStyle {
    match shape {
        LaneShape::Collapsed => LaneFlexStyle {
            flex: format!("0 0 {}", px(COLLAPSED_LANE_WIDTH_PX)),
            width: Some(px(COLLAPSED_LANE_WIDTH_PX)),
            min_width: None,
            max_width: None,
        },
        LaneShape::Shrunk => LaneFlexStyle {
            flex: "0 0 auto".to_owned(),
            width: Some(format!("var({SHRUNK_LANE_WIDTH_PROPERTY}, max-content)")),
            min_width: None,
            max_width: Some(px(range.max_px.unwrap_or(WIDE_PX))),
        },
        LaneShape::Shared => LaneFlexStyle {
            flex: format!("1 0 {}", px(range.min_px)),
            width: None,
            min_width: Some(px(range.min_px)),
            max_width: range.max_px.map(px),
        },
    }
}

/// Another text whenever a column changes shape.
#[must_use]
pub fn lane_shapes_key<'a>(shapes: impl IntoIterator<Item = (&'a str, LaneShape)>) -> String {
    let entries: Vec<String> = shapes
        .into_iter()
        .map(|(id, shape)| format!("{id}:{}", shape.as_str()))
        .collect();
    entries.join("|")
}
