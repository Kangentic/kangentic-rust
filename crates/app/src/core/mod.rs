//! The core process: the databases, the settings and the terminals. It goes on when the window closes, and ends
//! when it is asked to.

mod accounts;
mod agents;
mod artifacts;
mod board;
mod browsers;
mod conversations;
mod desk;
mod diagnostics;
mod first_board;
mod git;
mod imports;
mod issue_links;
mod no_agents;
mod no_design_agent;
mod no_task_agents;
mod no_workflow_agents;
mod nothing_yet;
mod outside;
mod own_files;
mod parts;
mod paths;
mod programs;
mod projects;
mod pull_requests;
mod pushes;
mod search;
mod services;
mod shared;
mod start;
mod system;
mod task_side;
mod tasks;
mod terminals;
#[cfg(test)]
mod tests;
mod thread;
mod tools;
mod tools_here;
mod workflows;

use std::process::ExitCode;
use std::sync::Arc;

use kangentic_core_link::{Claim, LinkError, Request, Role, Services, claim};
use kangentic_run_guard::RunGuard;
use tokio::runtime::Handle;
use tokio::sync::Notify;

pub use self::start::{CoreProgram, find_core, stop_core, write_failure};

use self::desk::{Desk, DeskError, Result};
use self::services::{AfterTheBoard, SERVICES};
use self::terminals::TaskTerminals;
use self::thread::DeskThread;
use crate::error::AppError;
use crate::marks::mark;
use crate::messages::{AskBuild, AskFirstBoard, BoardCanBeUsed, OpenTerminalOf, StopCore};

/// Runs until somebody asks it to stop. `build` is what it says when a window asks which build it is.
pub fn run(guard: &RunGuard, build: String) -> std::result::Result<ExitCode, AppError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .map_err(AppError::io("the core cannot start its threads"))?;
    runtime.block_on(async {
        // Before anything is opened, because only the one that has the claim may write.
        let claim = match claim(guard, Role::Core) {
            Err(LinkError::AlreadyRunning { .. }) => return Ok(ExitCode::SUCCESS),
            claim => claim?,
        };
        let desk = DeskThread::start(guard, Handle::current())
            .map_err(AppError::io("the core cannot open its data folder"))?;
        mark("core-databases-open");
        serve(claim, &desk, build).await?;
        Ok(ExitCode::SUCCESS)
    })
}

/// Answers every `R` on the desk's thread, in the order they came.
fn on<R: Request>(
    services: &mut Services,
    desk: &DeskThread,
    work: impl Fn(&Desk, R) -> Result<R::Answer> + Send + Sync + 'static,
) -> std::result::Result<(), LinkError> {
    let (desk, work) = (desk.clone(), Arc::new(work));
    services.answer(move |_, asked: R| {
        let work = Arc::clone(&work);
        desk.ask(move |desk| work(desk, asked))
    })
}

/// What the databases answer.
fn answer_from_the_desk(services: &mut Services, desk: &DeskThread) -> std::result::Result<(), LinkError> {
    on(services, desk, tasks::move_to)
}

/// The terminals open and close on the desk's thread too, so one never outlives its task.
fn answer_with_terminals(
    services: &mut Services,
    desk: &DeskThread,
    terminals: &Arc<TaskTerminals>,
) -> std::result::Result<(), LinkError> {
    let terminals = Arc::clone(terminals);
    on(services, desk, move |desk, OpenTerminalOf { task_id }| {
        if desk.project(None)?.tasks().get_by_id(&task_id)?.is_none() {
            return Err(DeskError::Refusal(format!("Task {task_id} not found")));
        }
        let _runtime = desk.runtime.enter();
        terminals.open(&task_id)
    })
}

async fn serve(claim: Claim, desk: &DeskThread, build: String) -> std::result::Result<(), LinkError> {
    desk.terminals.connect(claim.terminals());
    let stop = Arc::new(Notify::new());
    let mut services = Services::new();
    services.share(desk.pushes.state())?;
    answer_from_the_desk(&mut services, desk)?;
    answer_with_terminals(&mut services, desk, &desk.terminals)?;
    nothing_yet::answer(&mut services)?;
    desk.register(&mut services)?;
    services.answer(move |_, AskBuild {}| {
        let build = build.clone();
        async move { Ok(build) }
    })?;
    let first_board = desk.clone();
    services.answer(move |window, AskFirstBoard {}| first_board.first_board(window))?;
    let after_the_board = Arc::new(AfterTheBoard::start(SERVICES, desk.clone()));
    let told = Arc::clone(&after_the_board);
    services.answer(move |_, BoardCanBeUsed {}| {
        told.board_can_be_used();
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
