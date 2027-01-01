//! The page: every screen that has landed, the stores they share, and what they need of each other.
//!
//! `app.rs` makes all of it once. Each crate names what it needs of the others in a trait, and a file of
//! `between` answers each.

pub mod app;
mod between;
mod desktop;
mod developer;
#[cfg(feature = "element-panes")]
mod element_panes;
mod frame;
mod guest_page;
mod heard;
mod keyboard;
#[cfg(not(feature = "element-panes"))]
mod page_panes;
#[cfg_attr(
    feature = "spec-page",
    allow(
        dead_code,
        reason = "that page writes no log, and so it hears of no panic"
    )
)]
pub mod place_again;
mod reload;
mod reports;

pub use app::use_app_provider;
