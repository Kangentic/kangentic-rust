//! Ends the terminal of a slot.

use kangentic_i18n::t;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::Running;
use kangentic_ui_stores_board::sessions::TransientKillOutcome;
use kangentic_ui_stores_board::window::ToastVariant;

use crate::command_terminal_page::CommandTerminalPage;

/// Ends the terminal of a slot of the open project, and says so when it may still run. The store reports the
/// error itself.
pub fn kill_command_terminal_in_slot(page: &CommandTerminalPage, slot: &str) -> Running<()> {
    let killed = page.project_id().map(|project_id| {
        page.sessions
            .kill_transient_session_by_slot(&project_id, slot, false)
    });
    let toasts = page.toasts.clone();
    page.start(async move {
        let Some(killed) = killed else {
            return;
        };
        if killed.await == TransientKillOutcome::Failed {
            toasts.add_toast(NewToast::timed(
                ToastVariant::Error,
                t!("Couldn't stop the terminal"),
                t!("Its process may still be running."),
            ));
        }
    })
}
