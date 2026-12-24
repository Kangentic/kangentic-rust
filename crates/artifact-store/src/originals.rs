//! Files as pages: the page a file is shown with, and the copy of it an agent can read.

pub mod brought;
pub mod claude;
pub mod claude_canvas;
pub mod conversions;
pub mod file;
pub mod link;
pub mod markdown;
pub mod office;
pub mod pane;

/// `file-originals-shared.ts`: a longer table is cut here, and says so.
pub const MAX_TABLE_ROWS: usize = 2000;
