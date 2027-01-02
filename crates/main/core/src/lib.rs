//! The core process: the databases, the settings and the terminals. It goes on when the window closes, and ends
//! when it is asked to.

mod accounts;
mod agent;
mod artifacts;
mod boards;
mod browser;
mod db;
mod desk;
mod developer;
mod diagnostics;
mod dictation;
mod git;
mod ipc;
mod log;
mod outside;
mod paths;
mod projects;
mod pty;
mod remote;
mod reports;
mod retrieval;
mod shared;
mod startup;
#[cfg(test)]
#[path = "../../window/src/testing.rs"]
mod testing;
#[cfg(test)]
mod tests;
mod thread;
mod transition_engine;
mod window;
mod workflows;

// What the page, the window and the core share, and what each program knows of itself.
use kangentic_app_link::{dev, messages, page_logged, start_list, window_arguments};
use kangentic_program::{failures, marks, place, shipped};

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use kangentic_core_link::{Claim, LinkError, Role, Services, claim};
use kangentic_ipc_handlers::register_all::nothing_yet;
use kangentic_program::ProgramError;
use kangentic_run_guard::RunGuard;
use tokio::runtime::Handle;

pub use crate::agent::agents::home_folder;
pub use crate::agent::may_start::{MayNotStart, MayStart};
pub use crate::agent::starting::{programs_of_host, user_home};
pub use crate::desk::app_paths;
pub use crate::dictation::become_dictation_worker;
pub use crate::paths::plain as plain_path;
pub use crate::reports::check_address;
pub use crate::retrieval::workers::{become_embed_worker, become_search_worker};
pub use crate::startup::app_program::{CARRIES_ON, is_played};
pub use crate::startup::from_app::{AsksThePreview, BrowserArguments, FromApp};
pub use crate::startup::start::{
    COPY, CoreProgram, answers_as, build_of, copy_of, copy_with_time, find_core, open_project,
    stop_core, write_failure,
};
pub use crate::startup::update_proof::{HOOKS, HOSTS};
pub use kangentic_agent_preview_limits::agents::{PreviewAgents, REAL, WHICH, mock_agent};
pub use kangentic_agent_preview_limits::programs::PreviewTerminals;
#[cfg(not(windows))]
pub use kangentic_browser_window_panes::without_windows::chromium_panes;
pub use kangentic_browser_window_panes::without_windows::{BROWSER_FOLDER, PANES_FOLDER};
#[cfg(windows)]
pub use kangentic_window::waiting_window::{
    ENDS_WITHIN, LOCK_IS_FREE_WITHIN, OPEN, SHOWN, SHOWS_WITHIN,
};

use crate::log::Records;
use crate::marks::mark;
use crate::messages::{AskBuild, AskFirstBoard, BoardCanBeUsed, StopCore, StopForUpdate};
use crate::pty::handover::Earlier;
use crate::startup::services::{AfterTheBoard, SERVICES};
use crate::thread::DeskThread;
#[cfg(windows)]
use kangentic_window::waiting_window::WaitingWindow;

/// Runs until somebody asks it to stop. `build` is what it says when a window asks which build it is.
pub fn run(
    guard: &RunGuard,
    build: String,
    from_app: FromApp,
) -> std::result::Result<ExitCode, ProgramError> {
    startup::from_app::hand_in(from_app);
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    let shares_pools = kangentic_diagnostics::memory::memory_pools::share_memory_pools();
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
        startup::home_install::find();
        startup::update_proof::find(guard);
        let earlier = Earlier::find(guard).await;
        let desk = DeskThread::start_with(guard, Handle::current(), &records, earlier)
            .map_err(ProgramError::io("the core cannot open its data folder"))
            .inspect_err(|_| records.end())?;
        mark("core-databases-open");
        #[cfg(windows)]
        desk.keep_one_ready(WaitingWindow::new(
            guard,
            from_app.browser_arguments,
            build.clone(),
            Handle::current(),
        ));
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
    let variables_and_copies = async move {
        homes.settled().await;
        startup::update_proof::make().await;
    };
    let after_the_board = Arc::new(AfterTheBoard::start(
        SERVICES,
        desk.clone(),
        variables_and_copies,
    ));
    let told = Arc::clone(&after_the_board);
    let pushes = desk.pushes.clone();
    services.answer(move |_, BoardCanBeUsed {}| {
        told.board_can_be_used();
        pushes.board_can_be_used();
        startup::home_install::board_can_be_used();
        async { Ok(()) }
    })?;
    let asked = Arc::clone(&stop);
    services.answer(move |_, StopCore {}| {
        asked.notify_one();
        async { Ok(()) }
    })?;
    let (asked, is_replaced) = (Arc::clone(&stop), Arc::clone(&desk.is_replaced));
    services.answer(move |_, StopForUpdate {}| {
        is_replaced.store(true, Ordering::Relaxed);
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
