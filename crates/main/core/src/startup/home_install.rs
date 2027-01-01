//! The versions of the app in the user's home folder on Linux, for the parts of the core. The program finds once which package it
//! was started from.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use kangentic_program::identity;
use kangentic_program::place::original_program;
use kangentic_updates::InstallPrograms;
use kangentic_updates::home::install::HomeInstall;
use kangentic_updates::home::versions_root;
use tokio::runtime::Handle;

use crate::outside::Log;

static HERE: OnceLock<Arc<HomeInstall>> = OnceLock::new();

/// Once in a program, before a part of the core writes a path of this app to the disk.
pub fn find() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let root = versions_root(identity::COMMAND, |name| {
        std::env::var_os(name).map(PathBuf::from)
    });
    let found = root
        .zip(original_program().ok())
        .and_then(|(root, program)| {
            HomeInstall::find(root, &program, Arc::new(InstallPrograms), Arc::new(Log))
        });
    if let Some(found) = found {
        // A second one would be the same.
        let _ = HERE.set(found);
    }
}

/// `None` where the package manager installs the updates, and in a test.
pub fn here() -> Option<Arc<HomeInstall>> {
    HERE.get().cloned()
}

/// A page says so, and nothing else does: a start without a board is one that failed.
pub fn board_can_be_used() {
    if let Some(home) = here() {
        home.confirm(&Handle::current());
    }
}
