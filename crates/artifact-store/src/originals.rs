//! Files as pages: the page a file is shown with, and the copy of it an agent can read.

pub mod conversions;
pub mod file;
pub mod markdown;
pub mod office;

/// `file-originals-shared.ts`: a longer table is cut here, and says so.
pub const MAX_TABLE_ROWS: usize = 2000;
