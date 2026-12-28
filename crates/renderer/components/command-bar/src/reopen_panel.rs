//! Opens the panel again after a restart of the app, when it was open and a terminal came back.

use std::cell::Cell;
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};

use kangentic_artifact_viewer::bridge::messages::sessions::WaitForCommandTerminalRestore;
use kangentic_ui_stores_board::Running;
use kangentic_ui_stores_board::sessions::select_live_command_terminal_slots;

use crate::command_terminal_page::CommandTerminalPage;

/// How often the main process is asked again when the terminals are still on their way back.
pub const RESTORE_WAIT_EXTRA_ASKS: u32 = 6;

/// Whether the next panel shows at once, with no entrance.
#[must_use]
pub fn is_panel_enter_skipped(page: &CommandTerminalPage) -> bool {
    page.memory.is_panel_enter_skipped.get()
}

pub fn clear_panel_enter_skip(page: &CommandTerminalPage) {
    page.memory.is_panel_enter_skipped.set(false);
}

/// Whether every terminal that comes back is back. A main process that cannot say counts as yes.
async fn restore_is_over(page: &CommandTerminalPage, project_id: &str) -> bool {
    let asked = page.ask(WaitForCommandTerminalRestore {
        project_id: project_id.to_owned(),
    });
    asked.await.unwrap_or(true)
}

fn reopen_still_wanted(page: &CommandTerminalPage, project_id: &str) -> bool {
    page.project_id().as_deref() == Some(project_id) && !page.sessions.get().command_bar_visible
}

fn updates_page_is_left(page: &CommandTerminalPage) -> bool {
    let updater = page.pages.updater.get();
    updater.launch_checked && !updater.landing
}

/// Waits until the Updates page is left, when the app opened on it.
async fn wait_for_updates_page_left(page: &CommandTerminalPage) {
    if updates_page_is_left(page) {
        return;
    }
    let is_left = Rc::new(Cell::new(false));
    let waiter = Rc::new(Cell::new(None::<Waker>));
    let _heard = page.pages.updater.subscribe({
        let (page, is_left, waiter) = (page.clone(), Rc::clone(&is_left), Rc::clone(&waiter));
        move |_, _| {
            if updates_page_is_left(&page) {
                is_left.set(true);
                if let Some(waiter) = waiter.take() {
                    waiter.wake();
                }
            }
        }
    });
    poll_fn(|context| {
        if is_left.get() {
            return Poll::Ready(());
        }
        waiter.set(Some(context.waker().clone()));
        Poll::Pending
    })
    .await;
}

/// Opens the panel of the project it was open for, once its terminals are back. When none came back the app
/// forgets that the panel was open.
pub fn reopen_command_terminal_panel_after_restart(
    page: &CommandTerminalPage,
    project_id: &str,
) -> Running<()> {
    page.start(reopen(page.clone(), project_id.to_owned()))
}

async fn reopen(page: CommandTerminalPage, project_id: String) {
    let project_id = project_id.as_str();
    let configs = page.configs.get();
    if configs
        .global_config
        .command_terminal_open_project_id
        .as_deref()
        != Some(project_id)
    {
        return;
    }
    page.sessions.set(|state| state.command_bar_opening = true);
    let mut is_over = restore_is_over(&page, project_id).await;
    page.sessions.set(|state| state.command_bar_opening = false);
    let mut asked = 0;
    while !is_over && asked < RESTORE_WAIT_EXTRA_ASKS && reopen_still_wanted(&page, project_id) {
        is_over = restore_is_over(&page, project_id).await;
        asked += 1;
    }

    wait_for_updates_page_left(&page).await;
    if page.pages.is_app_page_showing() || !reopen_still_wanted(&page, project_id) {
        return;
    }

    // This window may not have heard of a terminal yet that is back.
    if !page.session_replica.sync_sessions().await {
        page.session_replica.sync_sessions().await;
    }
    if !reopen_still_wanted(&page, project_id) {
        return;
    }
    let sessions = &page.sessions.get().sessions;
    if select_live_command_terminal_slots(sessions, Some(project_id)).is_empty() {
        if is_over {
            page.configs.save_command_terminal_open_project(None);
        }
        return;
    }
    page.memory.is_panel_enter_skipped.set(true);
    page.sessions
        .set(|state| state.pending_open_command_terminal = true);
}
