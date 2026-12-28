//! The program an agent's CLI starts as a hook. See `kangentic_agent_core::hook`.
//!
//! On macOS the terminals start their programs through it too, because it is small and beside the app.

use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(target_os = "macos")]
    {
        use kangentic_pty_host::system_terminals::{HELPER_ARGUMENT, become_program};
        let mut arguments = std::env::args_os().skip(1);
        if arguments
            .next()
            .is_some_and(|first| first == HELPER_ARGUMENT)
        {
            become_program(arguments);
            return ExitCode::FAILURE;
        }
    }
    ExitCode::from(kangentic_agent_core::hook::program::main(
        std::env::args_os().skip(1),
    ))
}
