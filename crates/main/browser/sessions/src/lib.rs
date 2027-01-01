//! Who owns a browser pane, what an agent may do in it, and its cookies, crashes and downloads.
//!
//! The page itself is `kangentic-browser-pane`'s, and driving it is `kangentic-browser-cdp`'s. This crate
//! decides whose page a call reaches, whether it may, and in what order calls run.

pub mod cookies;
pub mod drive;
pub mod guest_page_script;
pub mod host;
pub mod lanes;
pub mod pane;
pub mod registry;

mod sync;
