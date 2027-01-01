//! The process that has the terminals. The core starts it, and it ends when the core does.
//!
//! It starts agents and ends processes, so it runs only where `core/src/agent/may_start.rs` lets it. The core has every program started
//! here, so in a preview the list of what may start (`crates/main/agent/preview-limits/src/programs.rs`) stands here too.

use std::process::ExitCode;

use kangentic_agent_bridge::agents_of_host;
use kangentic_agent_copilot::Machine;
use kangentic_core::{MayStart, PreviewTerminals, app_paths, programs_of_host, user_home};
use kangentic_pty_host::entry::system::{ScreenParts, Starts, run_system_host};
use kangentic_pty_host::system_terminals::SystemTerminals;
use kangentic_pty_screen_grid::ScreenGrid;
use kangentic_pty_sessions::typing::prompt_drafts::PromptDraftLedger;
use kangentic_run_guard::RunGuard;

use crate::dev::IS_DEV;
use crate::error::AppError;
use crate::place::Place;

/// Terminals on Windows get Microsoft's newer console, which ships with the app. The built-in one changes what
/// agents print, loses the answer for the background color, and can miss the last of many new sizes.
#[cfg(windows)]
const HAS_NEWER_CONSOLE: bool = true;

/// Decides it for one preview: `1` for the newer one, and `0` for the one built into Windows.
#[cfg(windows)]
const NEWER_CONSOLE_VARIABLE: &str = "KANGENTIC_PORT_NEWER_CONSOLE";

/// Without its files the terminals keep the console built into Windows.
#[cfg(windows)]
fn choose_console() {
    use crate::shipped::{CONSOLE_FOLDER, libraries};
    let asked = std::env::var_os(NEWER_CONSOLE_VARIABLE).filter(|_| IS_DEV);
    if !asked.map_or(HAS_NEWER_CONSOLE, |value| value == "1") {
        return;
    }
    match libraries(CONSOLE_FOLDER) {
        Ok(Some(folder)) => {
            match kangentic_pty_host::system_terminals::use_newer_console(&folder) {
                Ok(()) => tracing::info!("[pty-host] terminals get the newer console"),
                Err(error) => {
                    tracing::warn!("[pty-host] the newer console cannot be used: {error}")
                }
            }
        }
        Ok(None) => tracing::warn!("[pty-host] the newer console is not here"),
        Err(error) => tracing::warn!("[pty-host] the newer console was not found: {error}"),
    }
}

/// Without the helper, as in a checkout that never built it, the terminals start their programs by `forkpty`.
#[cfg(target_os = "macos")]
fn choose_helper() {
    match crate::shipped::beside_this_program() {
        Ok(folder) => {
            let helper = folder.join(crate::shipped::HOOK_PROGRAM);
            kangentic_pty_host::system_terminals::use_terminal_helper(&helper);
        }
        Err(error) => tracing::warn!("[pty-host] the terminals have no helper: {error}"),
    }
}

/// Runs until the core lets go of it.
pub fn run(may_start: MayStart, guard: &RunGuard, place: &Place) -> Result<ExitCode, AppError> {
    #[cfg(windows)]
    choose_console();
    #[cfg(target_os = "macos")]
    choose_helper();
    let paths = app_paths(guard)?;
    let folder = paths.config_dir();
    let home = match may_start.own_home(folder) {
        Some(home) => home,
        None => user_home().unwrap_or_default(),
    };
    let starts = match may_start {
        MayStart::InTestBox(_) => Starts::default(),
        MayStart::InPreview(_, agents) => {
            // The core tries a copy of the worktree once more, and has this program do it.
            let previewed = place
                .checkout
                .as_ref()
                .map(|checkout| checkout.display().to_string());
            Starts {
                processes: programs_of_host(guard, agents, folder, previewed),
                terminals: Box::new(PreviewTerminals(SystemTerminals)),
                has_ssh: false,
            }
        }
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .map_err(AppError::io("the terminal host cannot start its threads"))?;
    let ended = runtime.block_on(run_system_host(guard, IS_DEV, starts, || ScreenParts {
        new_grid: Box::new(ScreenGrid::new),
        drafts: Box::<PromptDraftLedger>::default(),
        agent_of: agents_of_host(Machine::system(home)),
    }))?;
    Ok(ExitCode::from(ended.exit_code()))
}
