//! What a terminal is started with: its shell, its environment, its folder and the line typed into it.

pub mod account_home_env;
pub mod agent_start_refused;
pub mod exited_console_input;
pub mod pty_spawn;
pub mod remote_spawn;
pub mod script_invocation;
pub mod shell_launch;
pub mod shell_resolver;
pub mod spawn_failure_handler;
pub mod start_error;
pub mod start_gate;
pub mod typed_launch;
pub mod typed_launch_input;

/// What fish is started with, on this computer and on an SSH host.
///
/// fish 4.1 and later asks the terminal what it supports as it starts, and runs nothing until an answer comes
/// or 10 s pass. Only a terminal on screen answers here. It is an argument and not `fish_features` in the
/// environment, which would replace the user's own value and reach every fish started inside.
pub const FISH_START_ARGS: [&str; 1] = ["--features=no-query-term"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_fish_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "fish-start-args") {
            case.assert_returns(&FISH_START_ARGS);
        }
    }
}
