//! How many cells fit in a terminal's box, and how large the type can be for a given number of cells.
//!
//! The same box always has to give the same answer: every other number of columns costs a resize of the
//! terminal's process and a full repaint by the agent. So nothing here may depend on what changes after a
//! terminal opens, such as which of its two buffers shows.

use serde::{Deserialize, Serialize};

const MINIMUM_COLS: f64 = 2.0;
const MINIMUM_ROWS: f64 = 1.0;
/// The type sizes [`FitMeasurements::propose_font_size_for_grid`] gives are steps of this.
pub const CONFORM_FONT_STEP_PX: f64 = 0.25;
/// Below this a held grid is not shown scaled, and the caller keeps its own fit.
pub const CONFORM_MIN_FONT_PX: f64 = 4.0;
/// The scrollbar's width before the page has laid it out. The style sheet's `::-webkit-scrollbar` has the same.
pub const FALLBACK_SCROLLBAR_WIDTH: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalDimensions {
    pub cols: u32,
    pub rows: u32,
}

/// Why a fit did not resize.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "kebab-case")]
pub enum FitBailReason {
    #[error("the terminal is not in the page yet")]
    NoElement,
    #[error("the renderer has not measured a cell yet")]
    ZeroCell,
    #[error("the box around the terminal has no size")]
    NoParentBox,
    #[error("the box gave no number of cells")]
    NonFiniteDims,
}

/// A cell's size in CSS pixels, as the renderer measured it at some type size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CellSize {
    pub width: f64,
    pub height: f64,
}

/// The widths of the element the terminal scrolls in (`.xterm-viewport`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollViewport {
    pub offset_width: f64,
    pub client_width: f64,
}

/// A terminal and the box around it, measured now.
///
/// The lengths are the computed styles in pixels, NaN for one that is no number. The part after the point is
/// dropped, as the original does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitMeasurements {
    /// Whether the terminal's element exists and is in another one.
    pub has_element: bool,
    pub cell: Option<CellSize>,
    pub parent_width: f64,
    pub parent_height: f64,
    /// Top and bottom.
    pub padding_vertical: (f64, f64),
    /// Left and right.
    pub padding_horizontal: (f64, f64),
    pub viewport: Option<ScrollViewport>,
}

struct FitInputs {
    cell: CellSize,
    width: f64,
    height: f64,
}

impl FitInputs {
    fn grid_of(&self, cell: CellSize) -> Option<TerminalDimensions> {
        Some(TerminalDimensions {
            cols: cell_count(self.width / cell.width, MINIMUM_COLS)?,
            rows: cell_count(self.height / cell.height, MINIMUM_ROWS)?,
        })
    }
}

/// Whole cells, at least `least`. `None` when it is no number, which `f64::max` alone would hide.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a whole number above 0, and no box holds four billion cells"
)]
fn cell_count(cells: f64, least: f64) -> Option<u32> {
    cells.is_finite().then(|| cells.floor().max(least) as u32)
}

impl FitMeasurements {
    /// The grid that fits, or why there is none. A caller that gets a grid always resizes the terminal to it,
    /// which does nothing when it has that size.
    ///
    /// A caller has to tell the two apart: a screen replayed into a grid that kept an older width stays
    /// wrapped at that width.
    pub fn describe_proposed_dimensions(&self) -> Result<TerminalDimensions, FitBailReason> {
        let inputs = self.fit_inputs()?;
        inputs
            .grid_of(inputs.cell)
            .ok_or(FitBailReason::NonFiniteDims)
    }

    /// The largest type size at which a fixed grid fits the box, or `None` when the box cannot be measured or
    /// the type would be too small.
    ///
    /// A terminal uses it while the main process holds its process at a grid of its own, and shows that grid
    /// scaled. A cell grows evenly enough with the type that one measurement does. The caller measures again
    /// afterwards, and steps down when rounding left the grid a pixel over.
    #[must_use]
    pub fn propose_font_size_for_grid(
        &self,
        cols: u32,
        rows: u32,
        current_font_size: f64,
    ) -> Option<f64> {
        let inputs = self.fit_inputs().ok()?;
        if cols == 0 || rows == 0 || current_font_size.is_nan() || current_font_size <= 0.0 {
            return None;
        }
        let across = inputs.width / (f64::from(cols) * inputs.cell.width);
        let down = inputs.height / (f64::from(rows) * inputs.cell.height);
        // One that is no number makes the whole no number, which `f64::min` would hide.
        let scale = if across.is_nan() {
            across
        } else {
            down.min(across)
        };
        if down.is_nan() || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let steps = (current_font_size * scale / CONFORM_FONT_STEP_PX).floor();
        Some(steps * CONFORM_FONT_STEP_PX).filter(|size| *size >= CONFORM_MIN_FONT_PX)
    }

    /// The cell the renderer measures at the terminal's type size now, or `None` before it has one.
    #[must_use]
    pub fn measure_cell(&self) -> Option<CellSize> {
        self.fit_inputs().ok().map(|inputs| inputs.cell)
    }

    /// The grid the box would take with another cell. A terminal that shows a held grid asks with the cell it
    /// measured at the user's own type size, since a cell rounds to device pixels and cannot be worked out.
    #[must_use]
    pub fn propose_dimensions_for_cell(&self, cell: CellSize) -> Option<TerminalDimensions> {
        let inputs = self.fit_inputs().ok()?;
        (cell.width > 0.0 && cell.height > 0.0).then(|| inputs.grid_of(cell))?
    }

    fn fit_inputs(&self) -> Result<FitInputs, FitBailReason> {
        if !self.has_element {
            return Err(FitBailReason::NoElement);
        }
        let is_measured = |cell: &CellSize| cell.width != 0.0 && cell.height != 0.0;
        let cell = self
            .cell
            .filter(is_measured)
            .ok_or(FitBailReason::ZeroCell)?;
        let parent_width = self.parent_width.trunc();
        let parent_height = self.parent_height.trunc();
        // A box in the middle of a change can be empty. The least grid would then reach the process and
        // break its real width. This is false for NaN too.
        if !(parent_width > 0.0 && parent_height > 0.0) {
            return Err(FitBailReason::NoParentBox);
        }
        let both = |(first, second): (f64, f64)| first.trunc() + second.trunc();
        Ok(FitInputs {
            cell,
            width: parent_width - both(self.padding_horizontal) - self.scrollbar_gutter(),
            height: parent_height - both(self.padding_vertical),
        })
    }

    /// The width the page keeps for the scrollbar, whichever buffer shows and whether or not there is
    /// anything to scroll.
    fn scrollbar_gutter(&self) -> f64 {
        match self.viewport {
            Some(viewport) if viewport.offset_width != 0.0 => {
                (viewport.offset_width - viewport.client_width).max(0.0)
            }
            _ => FALLBACK_SCROLLBAR_WIDTH,
        }
    }
}
