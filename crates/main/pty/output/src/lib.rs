//! What a terminal wrote, held and sampled, and which processes belong to a task.
//!
//! - [`buffer`] keeps each terminal's output: the ring a window replays, the parsed screen behind it, what
//!   still has to be sent, and when to hold the source up.
//! - [`process_tag`] finds the processes a task started, and says which of them a finished task may stop.
//!
//! **Lengths and offsets are UTF-16 units,** as in the original. A window, a phone and the program that owns
//! the terminal compare them, so they count what JavaScript's `length` counts. A place *inside* a text that
//! a caller cuts at is a byte index, because that is what Rust cuts at.
//!
//! **No logic here reads a clock.** A function that needs the time takes it, in milliseconds since 1970. Only
//! the real system calls read one, to limit how long a tool may run and how old a listing may be.

pub mod buffer;
pub mod process_tag;
mod text;
