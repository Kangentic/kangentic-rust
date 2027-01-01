//! The versions of the app in the user's home folder on Linux, for the parts of the core. The program finds once which package it
//! was started from.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use kangentic_program::identity;
use kangentic_program::place::original_program;
use kangentic_program::shipped::beside_this_program;
use kangentic_updates::InstallPrograms;
use kangentic_updates::home::install::HomeInstall;
use kangentic_updates::home::{current, versions_root};
use tokio::runtime::Handle;

use crate::outside::Log;

static HERE: OnceLock<Arc<HomeInstall>> = OnceLock::new();
/// The folder to name to agents, for a version that is deleted one day.
static FOR_AGENTS: OnceLock<PathBuf> = OnceLock::new();

/// Once in a program, before a part of the core writes a path of this app to the disk.
pub fn find() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let root = versions_root(identity::COMMAND, |name| {
        std::env::var_os(name).map(PathBuf::from)
    });
    let Some((root, program)) = root.zip(original_program().ok()) else {
        return;
    };
    let found = HomeInstall::find(
        root.clone(),
        &program,
        Arc::new(InstallPrograms),
        Arc::new(Log),
    );
    // A build that nobody installed leaves the link of an installed app alone. A version whose package was removed still has one.
    let follows = found.is_some() || program.starts_with(&root);
    if let Some(folder) = follows
        .then(|| current::follow(&root, &program, Arc::new(Log)))
        .flatten()
    {
        // A second one would be the same.
        let _ = FOR_AGENTS.set(folder);
    }
    if let Some(found) = found {
        // As above.
        let _ = HERE.set(found);
    }
}

/// The folder with the hook program and the plugins, in words that stay right after an update. Agents keep them in files.
pub fn folder_for_agents() -> std::io::Result<PathBuf> {
    FOR_AGENTS
        .get()
        .cloned()
        .map_or_else(beside_this_program, Ok)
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
