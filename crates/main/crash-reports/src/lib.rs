//! Writes down how a program of the app ended, so that the core can report it.
//!
//! Every program of the app installs [`Hook`] first thing. A panic then becomes a [`Record`] in the [`Spool`], a folder in
//! the app's data folder. A crash that is no panic becomes one too through
//! [`Catcher`], with a dump beside it. Nothing here uses the network. Only the core sends, when it has the time, so a crash during the start is not lost.
//!
//! **Nothing of the user is in a record.** It has the place in the code and never the words of a panic, because those can hold a path
//! or a title. A dump is built anew from a list of allowed parts (`dump.rs`).
//!
//! Without an address in the build, or with a switch off, [`Switches::spool`] gives nothing, and then no hook, no
//! thread, no folder and no dump is made. A build that is no release needs a switch that is on as well.

mod dump;
mod modules;
mod native;
mod panic_words;
mod panics;
mod place;
mod record;
mod release;
mod repeats;
mod spool;
mod switches;

pub use dump::{DumpError, OWN_FOLDER, without_user_data};
pub use modules::stack_here;
pub use native::{Catcher, CatcherError, HELPER, become_helper};
pub use panic_words::without_panic_words;
pub use panics::Hook;
pub use place::Place;
pub use record::{Build, Frame, Kind, Module, ProgramName, Record};
pub use release::{address, address_for_a_build, has_address, is_release};
pub use repeats::Repeats;
pub use spool::{Kept, Spool, is_crash};
pub use switches::Switches;
