//! The engine below the app's updater: it reads the feed of a release, downloads the package for this computer, checks it, and
//! starts the installer.
//!
//! A release has one set of files for this app and for the Electron app before it. So the feed, the folder of the download and
//! the arguments of an installer are the ones that `electron-updater` knows.
//!
//! - [`feed`] and `choice` read what a release says, and `look` asks for it over the `net`.
//! - `download` keeps one package on the disk, and gives it out only when its SHA-512 is the one of the feed.
//! - [`install`] checks who signed it, where the system has signatures, and hands it over.
//! - [`home`] knows the versions in the home folder of a Linux user.
//! - [`install_at_launch`] installs on Windows what is there already, before the app opens.
//! - [`Engine`] is what the updater of the app drives, and [`News`] connects the two.

mod choice;
mod download;
mod engine;
mod fault;
pub mod feed;
pub mod home;
pub mod install;
mod launch_install;
mod look;
mod net;
mod news;
mod system;

pub use engine::{Engine, KIND_FILE};
pub use launch_install::{Launch, install_at_launch};
pub use news::{News, NewsParts, ThisProgram};
pub use system::InstallPrograms;
