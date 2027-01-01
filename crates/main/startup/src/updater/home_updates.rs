//! What the updater asks of the versions in the home folder of a Linux user.
//!
//! An update that is unpacked there needs no password, and the installed package starts it. Only an app whose package can do that
//! has them, and every other one is updated by its package manager.

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;

/// How an unpack ended that did not fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unpacked {
    /// The version can start from the home folder.
    Ready,
    /// It asks for a newer package than this computer has, so the package manager installs it.
    NeedsPackage,
    /// This Linux is too old for it, from the home folder and from a package.
    UnsupportedSystem,
}

/// See the module.
pub trait HomeUpdates {
    /// Keeps the setting "Automatic updates" where the package reads it at a start.
    fn note_auto_update(&self, is_enabled: bool);

    /// The folder that the installed package has for its files.
    fn package_folder(&self) -> String;

    /// Whether an rpm is installed, which a deb cannot replace.
    fn is_rpm(&self) -> bool;

    /// Whether the version can go into the home folder.
    fn can_install(&self, version: &str) -> bool;

    /// Whether there is a newer version that only the package manager can install.
    fn has_version_for_package_manager(&self) -> bool;

    /// Whether the next start may open the version from the home folder.
    fn is_installed(&self, version: &str) -> bool;

    /// Unpacks a deb. It starts within this call. An error says when a program of it was ended or took too long, which tells
    /// nothing about the package or the folder.
    fn install(
        &self,
        version: &str,
        deb: &str,
    ) -> LocalBoxFuture<'static, Result<Unpacked, Caught>>;

    /// From now on only the package manager installs the version.
    fn leave_to_package_manager(&self, version: &str);

    /// The next start opens this version, also with automatic updates off.
    fn select(&self, version: &str);
}
