//! The core process: the databases, the settings and the terminals. It goes on when the window closes, and ends
//! when it is asked to.

mod backlog;
mod columns;
mod desk;
mod first_board;
mod nothing_yet;
mod outside;
mod projects;
mod pushes;
mod services;
mod settings;
mod start;
mod tasks;
mod terminals;
#[cfg(test)]
mod tests;

use std::process::ExitCode;
use std::sync::Arc;

use kangentic_artifact_viewer::bridge::messages;
use kangentic_core_link::{Claim, LinkError, Request, Role, Services, claim};
use kangentic_run_guard::RunGuard;
use tokio::runtime::Handle;
use tokio::sync::Notify;

pub use self::start::{CoreProgram, find_core, stop_core, write_failure};

use self::desk::{Desk, DeskError, DeskThread, Result};
use self::services::{AfterTheBoard, SERVICES};
use self::terminals::TaskTerminals;
use crate::error::AppError;
use crate::marks::mark;
use crate::messages::{AskBuild, BoardCanBeUsed, OpenTerminalOf, StopCore};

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

/// What the databases and the settings answer.
fn answer_from_the_desk(services: &mut Services, desk: &DeskThread) -> std::result::Result<(), LinkError> {
    on(services, desk, first_board::read)?;

    on(services, desk, tasks::list)?;
    on(services, desk, tasks::list_archived)?;
    on(services, desk, tasks::list_archived_preview)?;
    on(services, desk, tasks::create)?;
    on(services, desk, tasks::update)?;
    on(services, desk, tasks::move_to)?;
    on(services, desk, tasks::unarchive)?;
    on(services, desk, tasks::bulk_unarchive)?;
    on(services, desk, tasks::set_detail_view_state)?;

    on(services, desk, columns::list)?;
    on(services, desk, columns::create)?;
    on(services, desk, columns::update)?;
    on(services, desk, columns::delete)?;
    on(services, desk, columns::reorder)?;
    on(services, desk, columns::list_automations)?;
    on(services, desk, columns::replace_automations)?;
    on(services, desk, columns::automation_runs)?;
    on(services, desk, columns::list_attachments)?;
    on(services, desk, columns::add_attachment)?;
    on(services, desk, columns::remove_attachment)?;
    on(services, desk, columns::attachment_data_url)?;

    on(services, desk, backlog::list)?;
    on(services, desk, backlog::create)?;
    on(services, desk, backlog::update)?;
    on(services, desk, backlog::delete)?;
    on(services, desk, backlog::bulk_delete)?;
    on(services, desk, backlog::reorder)?;
    on(services, desk, backlog::rename_label)?;
    on(services, desk, backlog::delete_label)?;
    on(services, desk, backlog::remap_priorities)?;
    on(services, desk, backlog::promote)?;
    on(services, desk, backlog::list_attachments)?;
    on(services, desk, backlog::add_attachment)?;
    on(services, desk, backlog::remove_attachment)?;
    on(services, desk, backlog::attachment_data_url)?;

    on(services, desk, projects::list)?;
    on(services, desk, projects::current)?;
    on(services, desk, projects::open)?;
    on(services, desk, projects::rename)?;
    on(services, desk, projects::set_default_model)?;
    on(services, desk, projects::set_default_effort)?;
    on(services, desk, projects::reorder)?;
    on(services, desk, projects::set_group)?;
    on(services, desk, projects::list_groups)?;
    on(services, desk, projects::create_group)?;
    on(services, desk, projects::update_group)?;
    on(services, desk, projects::delete_group)?;
    on(services, desk, projects::reorder_groups)?;
    on(services, desk, projects::set_group_collapsed)?;
    on(services, desk, projects::list_branches)?;
    on(services, desk, projects::resolve_ref)?;

    on(services, desk, settings::get)?;
    on(services, desk, settings::get_global)?;
    on(services, desk, settings::set)?;
    on(services, desk, settings::set_sync)?;
    on(services, desk, settings::overrides)?;
    on(services, desk, settings::set_overrides)?;
    on(services, desk, settings::overrides_by_path)?;
    on(services, desk, settings::set_overrides_by_path)?;
    on(services, desk, settings::sync_default)?;
    on(services, desk, settings::exists)?;
    on(services, desk, settings::export)?;
    on(services, desk, settings::apply)?;
    on(services, desk, settings::last_warnings)?;
    on(services, desk, settings::profiles)?;
    on(services, desk, settings::set_profiles)?;
    on(services, desk, settings::shortcuts)?;
    on(services, desk, settings::set_shortcuts)?;
    on(services, desk, settings::prompts)?;
    on(services, desk, settings::change_prompts)?;
    on(services, desk, settings::set_base_branch)?;
    on(services, desk, settings::set_stop_script)
}

/// The terminals open and close on the desk's thread too, so one never outlives its task.
fn answer_with_terminals(
    services: &mut Services,
    desk: &DeskThread,
    terminals: Arc<TaskTerminals>,
) -> std::result::Result<(), LinkError> {
    let playing = Arc::clone(&terminals);
    on(services, desk, move |desk, asked: messages::tasks::Delete| {
        let id = asked.id.clone();
        tasks::delete(desk, asked)?;
        playing.close(&id);
        Ok(())
    })?;
    let playing = Arc::clone(&terminals);
    on(services, desk, move |desk, asked: messages::tasks::BulkDelete| {
        let done = tasks::bulk_delete(desk, &asked)?;
        let is_there = |id: &String| done.failures.iter().any(|failure| &failure.id == id);
        for id in asked.ids.iter().filter(|id| !is_there(id)) {
            playing.close(id);
        }
        Ok(done)
    })?;
    let playing = Arc::clone(&terminals);
    on(services, desk, move |desk, asked: messages::backlog::Demote| {
        let item = backlog::demote(desk, &asked)?;
        playing.close(&asked.input.task_id);
        Ok(item)
    })?;
    on(services, desk, move |desk, OpenTerminalOf { task_id }| {
        if desk.project(None)?.tasks().get_by_id(&task_id)?.is_none() {
            return Err(DeskError::Refusal(format!("Task {task_id} not found")));
        }
        let _runtime = desk.runtime.enter();
        Ok(terminals.open(&task_id)?)
    })
}

async fn serve(claim: Claim, desk: &DeskThread, build: String) -> std::result::Result<(), LinkError> {
    let terminals = Arc::new(TaskTerminals::new(claim.terminals()));
    let stop = Arc::new(Notify::new());
    let mut services = Services::new();
    services.share(desk.pushes.state())?;
    answer_from_the_desk(&mut services, desk)?;
    answer_with_terminals(&mut services, desk, terminals)?;
    nothing_yet::answer(&mut services)?;
    services.answer(move |_, AskBuild {}| {
        let build = build.clone();
        async move { Ok(build) }
    })?;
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
