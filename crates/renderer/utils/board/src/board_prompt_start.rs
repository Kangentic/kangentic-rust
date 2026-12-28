//! Starts a prompt picked in the toolbar's Prompts menu in the background, and says how any start of one
//! went. The panel's own window says the same when the terminal starts there.

use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_shared_domain::pop_out::pop_out_instance_key;
use kangentic_shared_types::{
    PopOutDescriptor, PopOutProjectParams, Session, SpawnTransientSessionResult,
};

use crate::open::{IpcFailureToastFields, TimedToastInput, ToastVariant, Toasts};
use crate::renderer_failure::RendererFailures;

/// The project the window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenProject {
    pub id: String,
    pub name: String,
}

/// What a start reads from the stores and asks of main.
pub trait PromptHost: Toasts {
    fn current_project(&self) -> Option<OpenProject>;
    /// Whether a page over all projects covers the board (`isCrossProjectPageShowing` in
    /// `src/renderer/hooks/useCrossProjectPage.ts`).
    fn is_cross_project_page_showing(&self) -> bool;
    /// Whether the window with this key is open (`openInstanceKeys` in
    /// `src/renderer/stores/pop-out-store.ts`).
    fn is_pop_out_open(&self, instance_key: &str) -> bool;
    /// Starts a terminal with the prompt. Main picks its slot.
    fn spawn_transient(
        &self,
        project_id: &str,
        prompt_id: &str,
    ) -> LocalBoxFuture<'static, Result<SpawnTransientSessionResult, CaughtError>>;
    /// Brings a window to the front. False when it is gone.
    fn focus_pop_out(
        &self,
        window: PopOutDescriptor,
    ) -> LocalBoxFuture<'static, Result<bool, CaughtError>>;
    fn is_command_bar_visible(&self) -> bool;
    fn request_command_terminal_reveal(&self, session: &Session);
}

/// The project, while it is the one the window shows. A toast says nothing about another board.
fn shown_project(host: &impl PromptHost, project_id: &str) -> Option<OpenProject> {
    host.current_project()
        .filter(|project| project.id == project_id)
}

fn warning(title: String, message: String) -> TimedToastInput {
    TimedToastInput {
        title,
        message: Some(message),
        variant: ToastVariant::Warning,
        reported: None,
    }
}

/// Says what went only partly right in a start that worked.
pub fn toast_board_prompt_start_warnings(
    host: &impl PromptHost,
    project_id: &str,
    result: &SpawnTransientSessionResult,
) {
    if shown_project(host, project_id).is_none() {
        return;
    }
    if result.prompt_delivery_error == Some(true) {
        host.add_toast(warning(
            t!("Prompt delivery uncertain"),
            t!("Check the terminal to see if the opening message arrived."),
        ));
    } else if let Some(error) = result
        .checkout_error
        .as_ref()
        .filter(|error| !error.is_empty())
    {
        host.add_toast(warning(t!("Couldn't check out branch"), error.clone()));
    }
}

/// Says that the start failed. Whoever started it reports the error.
pub fn toast_board_prompt_failed(
    host: &impl PromptHost,
    project_id: &str,
    error: &CaughtError,
    failure_fields: IpcFailureToastFields,
) {
    if shown_project(host, project_id).is_some() {
        let title = t!("Couldn't run the prompt");
        host.add_toast(failure_fields(error).into_toast(title));
    }
}

/// Says that every slot is taken, so the prompt has no terminal to open in.
pub fn toast_no_terminal_for_board_prompt(toasts: &impl Toasts) {
    toasts.add_toast(warning(
        t!("Couldn't run the prompt"),
        t!("Stop a terminal first."),
    ));
}

/// Starts a prompt with no panel to start it in: the terminals have a window of their own, or the panel went
/// before it could take the prompt.
///
/// The terminal shows in that window, or in the panel when it is up by then. `open_panel` opens a hidden
/// panel on it. Without that, a panel the user closed stays closed.
pub async fn start_board_prompt_in_background(
    host: &impl PromptHost,
    failures: &RendererFailures,
    failure_fields: IpcFailureToastFields,
    project_id: &str,
    prompt_id: &str,
    open_panel: Option<impl FnOnce(&str)>,
) {
    if let Err(error) = start(host, project_id, prompt_id, open_panel).await {
        failures.report_renderer_failure(
            "command_terminal",
            "launch_board_prompt",
            &error,
            HandledErrorContexts::default(),
        );
        toast_board_prompt_failed(host, project_id, &error, failure_fields);
    }
}

async fn start(
    host: &impl PromptHost,
    project_id: &str,
    prompt_id: &str,
    open_panel: Option<impl FnOnce(&str)>,
) -> Result<(), CaughtError> {
    let result = host.spawn_transient(project_id, prompt_id).await?;
    toast_board_prompt_start_warnings(host, project_id, &result);
    // A project or a page the user opened since the pick goes before showing the terminal.
    let project_to_reveal =
        || shown_project(host, project_id).filter(|_| !host.is_cross_project_page_showing());
    let Some(project) = project_to_reveal() else {
        return Ok(());
    };
    let window = |focus_session_id| {
        PopOutDescriptor::CommandTerminal(PopOutProjectParams {
            project_id: project.id.clone(),
            project_name: project.name.clone(),
            focus_session_id,
        })
    };
    if host.is_pop_out_open(&pop_out_instance_key(&window(None))) {
        let focused = host
            .focus_pop_out(window(Some(result.session.id.clone())))
            .await?;
        if focused || project_to_reveal().is_none() {
            return Ok(());
        }
    }
    if open_panel.is_some() || host.is_command_bar_visible() {
        host.request_command_terminal_reveal(&result.session);
        if let Some(open_panel) = open_panel {
            open_panel(&result.session.id);
        }
    }
    Ok(())
}
