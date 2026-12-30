//! A script of the user's own, which prints the items to import as JSON.

mod adapter;
#[cfg(test)]
mod fake_scripts;
mod parse_output;
mod runner;
mod scripts_here;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../shared/src/testing.rs"]
mod testing;
#[cfg(test)]
mod tests;

// The modules name these as `crate::error`.
use kangentic_boards_shared::{answer, error, js, js_date, outside, shared};

pub use adapter::{ImportScriptAdapter, URL_PARSER};
pub use runner::{
    HostCommand, HostCommandResult, HostCommands, HostFolder, LocalScripts, ScriptEvent,
    ScriptHosts, ScriptInvocation, ScriptProcess,
};
pub use scripts_here::{ScriptsHere, UsersShell};

// The registry's tests use the made-up scripts too, which name this crate from the outside.
#[cfg(test)]
extern crate self as kangentic_boards_import_script;
