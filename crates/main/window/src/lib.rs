//! The windows and the desktop around them, as the core works with them: what it tells the pages, what it asks of the
//! program that holds the windows, and the window that waits for the next start.
//!
//! The windows are in the program of `crates/app`. Here is the core's end of the line to it.

pub mod desktop;
pub mod link;
pub mod pushes;
#[cfg(test)]
mod testing;
#[cfg(windows)]
pub mod waiting_window;
