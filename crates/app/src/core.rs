//! The core process: the databases, the settings and the terminals. It goes on when the window closes, and ends
//! when it is asked to.

mod accounts;
mod agent_parts;
mod agents;
mod app_program;
mod artifacts;
mod awake;
mod background_answers;
mod board;
#[cfg(not(windows))]
mod box_secrets;
mod browsers;
mod command_terminals;
mod conversations;
mod database_dialog;
mod database_reports;
mod design_adapters;
mod design_agents;
mod design_app;
mod design_serves;
mod design_store;
mod desk;
mod desktop;
mod desktop_side;
mod developer;
mod diagnostics;
mod dictation;
mod first_board;
mod folder_check;
mod from_app;
mod git;
mod hosts;
mod import_scripts;
mod imports;
mod intervals;
mod issue_links;
mod live;
mod live_monitor;
mod live_sessions;
mod live_typing;
mod log;
mod may_start;
mod memory_census;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod memory_pools;
mod moves;
mod naming;
mod news;
mod no_agents;
mod no_design_agent;
mod no_task_agents;
mod no_workflow_agents;
mod outside;
mod own_files;
mod own_homes;
mod owner_words;
mod panes;
mod parts;
mod passes;
mod paths;
mod phones;
mod plan_approvals;
mod pop_outs;
mod preview_agents;
mod preview_programs;
mod program_answers;
mod programs;
mod projects;
mod prompt_host;
mod pull_requests;
mod pushes;
mod quit;
mod removed_worktrees;
mod reports;
mod search;
mod services;
mod session_messages;
mod session_side;
mod shared;
mod shells;
mod spawn_helper;
mod spawns;
mod start;
mod starting;
mod steering;
mod stretches;
mod system;
#[cfg(windows)]
mod system_events;
mod task_side;
#[cfg(test)]
mod tests;
mod thread;
mod tools;
mod tools_here;
mod turn_ends;
mod upkeep;
#[cfg(windows)]
mod waiting_window;
mod window_link;
mod window_place;
mod workers;
mod workflow_agents;
mod workflows;

use std::process::ExitCode;
use std::sync::Arc;

use kangentic_core_link::{Claim, LinkError, Role, Services, claim};
use kangentic_ipc_handlers::nothing_yet;
use kangentic_program::ProgramError;
use kangentic_run_guard::RunGuard;
use tokio::runtime::Handle;

pub use self::agents::home_folder;
pub use self::app_program::{CARRIES_ON, facts, is_test};
pub use self::desk::app_paths;
pub use self::dictation::become_dictation_worker;
pub use self::from_app::{AsksThePreview, BrowserArguments, FromApp};
pub use self::may_start::{MayNotStart, MayStart};
#[cfg(not(windows))]
pub use self::panes::chromium_panes;
pub use self::panes::{BROWSER_FOLDER, PANES_FOLDER};
pub use self::paths::plain as plain_path;
pub use self::preview_agents::{PreviewAgents, REAL, WHICH, mock_agent};
pub use self::preview_programs::PreviewTerminals;
pub use self::reports::check_address;
pub use self::start::{
    COPY, CoreProgram, answers_as, build_of, copy_of, copy_with_time, find_core, open_project,
    stop_core, write_failure,
};
pub use self::starting::{programs_of_host, user_home};
#[cfg(windows)]
pub use self::waiting_window::{ENDS_WITHIN, LOCK_IS_FREE_WITHIN, OPEN, SHOWN, SHOWS_WITHIN};
pub use self::workers::{become_embed_worker, become_search_worker};

use self::log::Records;
use self::services::{AfterTheBoard, SERVICES};
use self::thread::DeskThread;
#[cfg(windows)]
use self::waiting_window::WaitingWindow;
use crate::marks::mark;
use crate::messages::{AskBuild, AskFirstBoard, BoardCanBeUsed, StopCore};

/// Runs until somebody asks it to stop. `build` is what it says when a window asks which build it is.
pub fn run(
    guard: &RunGuard,
    build: String,
    from_app: FromApp,
) -> std::result::Result<ExitCode, ProgramError> {
    from_app::hand_in(from_app);
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    let shares_pools = memory_pools::share_memory_pools();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .map_err(ProgramError::io("the core cannot start its threads"))?;
    let mut is_broken = false;
    let ended = runtime.block_on(async {
        // Before anything is opened, because only the one that has the claim may write.
        let claim = match claim(guard, Role::Core) {
            Err(LinkError::AlreadyRunning { .. }) => return Ok(ExitCode::SUCCESS),
            claim => claim?,
        };
        let records = Records::new(guard, Handle::current());
        records.hear();
        // Nobody writes the log down before this.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if !shares_pools {
            tracing::warn!("[CORE] the allocator took no limit for its memory pools");
        }
        records.reports.send_earlier_failures().await;
        let desk = DeskThread::start_with(guard, Handle::current(), &records)
            .map_err(ProgramError::io("the core cannot open its data folder"))
            .inspect_err(|_| records.end())?;
        mark("core-databases-open");
        #[cfg(windows)]
        desk.keep_one_ready(WaitingWindow::new(guard, build.clone(), Handle::current()));
        let served = serve(claim, &desk, build).await;
        records.end();
        served?;
        is_broken = desk.is_broken();
        Ok(ExitCode::SUCCESS)
    });
    if is_broken {
        // What it still had under way waits for a thread that is gone.
        runtime.shutdown_background();
        return Ok(ExitCode::FAILURE);
    }
    ended
}

async fn serve(
    claim: Claim,
    desk: &DeskThread,
    build: String,
) -> std::result::Result<(), LinkError> {
    let stop = Arc::clone(&desk.stop);
    let mut services = Services::new();
    services.share(desk.pushes.state())?;
    nothing_yet::answer(&mut services, desk.has_sessions, desk.reaches_others)?;
    desk.register(&mut services)?;
    services.answer(move |_, AskBuild {}| {
        let build = build.clone();
        async move { Ok(build) }
    })?;
    let first_board = desk.clone();
    services.answer(move |window, AskFirstBoard {}| first_board.first_board(window))?;
    let homes = desk.homes.clone();
    let login_shell = async move { homes.settled().await };
    let after_the_board = Arc::new(AfterTheBoard::start(SERVICES, desk.clone(), login_shell));
    let told = Arc::clone(&after_the_board);
    let pushes = desk.pushes.clone();
    services.answer(move |_, BoardCanBeUsed {}| {
        told.board_can_be_used();
        pushes.board_can_be_used();
        async { Ok(()) }
    })?;
    let asked = Arc::clone(&stop);
    services.answer(move |_, StopCore {}| {
        asked.notify_one();
        async { Ok(()) }
    })?;
    let ended = async {
        stop.notified().await;
        after_the_board.no_longer();
        // While the claim still holds. After it another core may open the same databases.
        desk.finish().await;
    };
    claim.serve(services, ended).await;
    Ok(())
}
