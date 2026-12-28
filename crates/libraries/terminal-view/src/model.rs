//! The terminal's content: lines of cells, the two screens and the history above them.

pub mod buffer;
mod charset;
pub mod color_code;
pub mod line;
mod links;
mod parse;
mod reflow;
mod style;
mod terminal;

pub use kangentic_shared_types::TerminalCursorStyle as CursorStyle;
pub use links::Link;
pub use terminal::{
    Activity, Content, Dirty, Event, Modes, MouseEncoding, MouseProtocol, Options, Terminal,
};
