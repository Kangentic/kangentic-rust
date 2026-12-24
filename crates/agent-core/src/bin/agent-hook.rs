//! The program an agent's CLI starts as a hook. See `kangentic_agent_core::hook`.

use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(kangentic_agent_core::hook::program::main(
        std::env::args_os().skip(1),
    ))
}
