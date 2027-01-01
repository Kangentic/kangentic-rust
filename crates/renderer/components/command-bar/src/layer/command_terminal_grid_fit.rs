//! The least room the terminals of the panel need.

use kangentic_ui_window_manager::store::geometry::ContainerSize;

/// The least one terminal can be used at.
pub const COMMAND_TERMINAL_FLOOR: ContainerSize = ContainerSize {
    width: 630.0,
    height: 200.0,
};

/// The least room for so many terminals, each at `floor` or more. With one expanded only that one counts.
#[must_use]
pub fn command_terminal_grid_minimum(
    terminal_count: usize,
    expanded: bool,
    floor: ContainerSize,
) -> ContainerSize {
    let columns = if !expanded && terminal_count >= 2 {
        2.0
    } else {
        1.0
    };
    let rows = if !expanded && terminal_count >= 3 {
        2.0
    } else {
        1.0
    };
    ContainerSize {
        width: columns * floor.width,
        height: rows * floor.height,
    }
}

/// The CSS `min-width` of the terminals. The rail keeps its own least width.
#[must_use]
pub fn command_terminal_area_min_width(grid_minimum_width: f64, rail_minimum_width: f64) -> String {
    format!("min({grid_minimum_width}px, calc(100% - {rail_minimum_width}px))")
}
