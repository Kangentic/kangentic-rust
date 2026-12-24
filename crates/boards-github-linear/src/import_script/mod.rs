//! A script of the user's own, which prints the items to import as JSON.

mod adapter;
mod parse_output;
mod runner;
#[cfg(test)]
pub(crate) mod tests;

pub use adapter::{ImportScriptAdapter, URL_PARSER};
pub use runner::{
    HostCommand, HostCommandResult, HostCommands, HostFolder, LocalScripts, ScriptEvent, ScriptHosts,
    ScriptInvocation, ScriptProcess,
};
