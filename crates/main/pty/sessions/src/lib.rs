//! The session manager: every terminal the app has, what runs in each, and what is typed into it.
//!
//! Everything here lives on the app's main thread, as the original does, and holds its state in `Rc` and
//! cells. No borrow is held while a listener, a trait or an `.await` runs, because each of them can call back.

pub mod agent;
pub mod events;
pub mod manager;
pub mod queue;
pub mod registry;
pub mod reports;
pub mod terminal_trace;
mod turns;
pub mod typing;
mod words;

pub use turns::Answer;

#[cfg(test)]
mod recordings;
#[cfg(test)]
mod testing;

/// The variable that has a program print links as links.
pub const HYPERLINK_ENV_KEY: &str = "FORCE_HYPERLINK";
