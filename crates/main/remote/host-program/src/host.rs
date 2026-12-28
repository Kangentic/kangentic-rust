//! The program with the real host under it. Nothing here decides anything.

use std::process::{ExitCode, exit};
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_bridge::agents_of_host;
use kangentic_agent_copilot::Machine;
use kangentic_pty_host::entry::system::{ScreenParts, core_on_a_host, ssh_programs};
use kangentic_pty_lifecycle::spawn::FISH_START_ARGS;
use kangentic_pty_screen_grid::ScreenGrid;
use kangentic_pty_sessions::typing::prompt_drafts::PromptDraftLedger;
use kangentic_remote_link::connection::system_clock;
use kangentic_remote_link::helper::helper_server::{
    CoreEvents, HelperOutside, HelperServerOptions, PtyCore,
};
use kangentic_remote_link::helper::host_files::Disk;
use kangentic_remote_link::helper::host_program::{COALESCE_MS, HostProgram};
use kangentic_remote_link::helper::system_host::SystemHost;
use kangentic_run_guard::TestBox;
use tokio::runtime::{Builder, Handle};

use crate::exit_steps::write_exit_steps;

/// The value of the parameter is the proof of where this is.
pub fn run(_: TestBox) -> ExitCode {
    let runtime = match Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let ended = runtime.block_on(async {
        let program = program();
        let home = program.home_directory.clone();
        let daemon = move || (options(&home), move |tell| core(tell, home.clone()));
        program
            .run(tokio::io::stdin(), tokio::io::stdout(), daemon)
            .await
    });
    if let Some(complaint) = ended.complaint {
        eprintln!("{complaint}");
    }
    // At once, as in the original. A thread that still reads the input would keep it alive.
    exit(ended.code)
}

fn program() -> HostProgram {
    let text = |path: std::path::PathBuf| path.to_string_lossy().into_owned();
    let mut args = std::env::args().skip(1);
    let own = std::env::current_exe().map(text).unwrap_or_default();
    HostProgram {
        program: std::iter::once(own).chain(args.next()).collect(),
        args: args.collect(),
        home_directory: std::env::home_dir().map(text).unwrap_or_default(),
        current_folder: std::env::current_dir().map(text).unwrap_or_default(),
        system: Arc::new(SystemHost::default()),
    }
}

fn options(home: &str) -> HelperServerOptions {
    let (programs, environment) = ssh_programs();
    let runtime = Handle::current();
    let outside = HelperOutside {
        files: Arc::new(Disk),
        programs,
        write_exit_steps: Arc::new(move |write, steps| write_exit_steps(&runtime, write, steps)),
        fish_start_args: FISH_START_ARGS.map(str::to_owned).to_vec(),
    };
    HelperServerOptions::new(
        home,
        environment(),
        std::process::id(),
        system_clock(),
        outside,
    )
}

/// The original has no such failure of its own. One would be uncaught there, and [`HostProgram`] writes down a panic as
/// that, in `last-exit.json` and the log. The daemon's error output goes nowhere.
#[expect(
    clippy::panic,
    reason = "a daemon without terminals ends, with the record of its end"
)]
fn core(tell: CoreEvents, home: String) -> Arc<dyn PtyCore> {
    let screens = move || ScreenParts {
        new_grid: Box::new(ScreenGrid::new),
        drafts: Box::<PromptDraftLedger>::default(),
        agent_of: agents_of_host(Machine::system(home)),
    };
    core_on_a_host(tell, Duration::from_millis(COALESCE_MS), screens)
        .unwrap_or_else(|error| panic!("the terminals cannot start: {error}"))
}
