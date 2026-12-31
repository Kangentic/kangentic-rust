//! The engine below the app's updater: it reads the feed of a release, downloads the package for this computer, checks it, and
//! starts the installer.
//!
//! A release has one set of files for this app and for the Electron app before it. So the feed, the folder of the download and
//! the arguments of an installer are the ones that `electron-updater` knows.
//!
//! - [`feed`] and [`choice`] read what a release says, and [`look`] asks for it over the [`net`].
//! - [`download`] keeps one package on the disk, and gives it out only when its SHA-512 is the one of the feed.
//! - [`install`] checks who signed it, where the system has signatures, and hands it over.
//! - [`Engine`] is what the updater of the app drives, and [`News`] connects the two.

pub mod choice;
pub mod download;
mod engine;
mod fault;
pub mod feed;
pub mod install;
pub mod look;
pub mod net;
mod news;
mod system;

pub use engine::{AppEnd, Engine, EngineParts, Here, Listener};
pub use fault::Fault;
pub use news::{News, NewsParts, ThisProgram};
pub use system::{InstallPrograms, can_write, idle_seconds, kernel_version, processor};
