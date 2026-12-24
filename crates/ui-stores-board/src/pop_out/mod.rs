//! A part of the app in a window of its own: `src/renderer/pop-out/`.
//!
//! - A window starts with [`read_descriptor`], and draws [`pop_out_surface_root::PopOutSurfaceRoot`], or
//!   [`pop_out_surface_root::PopOutWarmShell`] when it was built ahead of the open it will serve.
//! - [`surface_registry`] says what each kind of window does. `surfaces` starts its stores, and `roots` draws it.
//! - What belongs to other crates comes through [`app`]: whoever starts a window gives one
//!   [`app::PopOutApp`] with [`app::use_pop_out_app_provider`].
//! - The main window uses [`pop_out_button`], [`detachable_surface_header`], [`use_pop_out_prewarm`] and
//!   [`pop_out_changed`].

pub mod app;
pub mod detachable_surface_header;
mod load_ambient_board;
pub mod page;
pub mod pop_out_button;
pub mod pop_out_changed;
pub mod pop_out_surface_root;
pub mod pop_out_title_bar;
pub mod pop_out_window_controls;
pub mod pop_out_window_frame;
pub mod read_descriptor;
mod roots;
pub mod surface_registry;
mod surfaces;
pub mod task_popped_out;
pub mod use_pop_out;
mod use_pop_out_bootstrap;
pub mod use_pop_out_prewarm;
pub mod use_pop_out_task_row;
mod use_task_pop_out_ownership;
