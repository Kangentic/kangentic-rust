//! The windows, as the core knows them.

pub mod desktop;
pub mod desktop_side;
pub mod pop_outs;
#[cfg(windows)]
pub mod waiting_window;
pub mod window_link;
pub mod window_place;
