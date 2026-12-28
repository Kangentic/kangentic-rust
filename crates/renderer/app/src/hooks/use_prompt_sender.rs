//! Sends a prompt of the board to an agent.

use kangentic_artifact_viewer::bridge::messages::{sessions, tasks};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::BoardPromptSendResultOutcome;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::start;

use crate::frame::{Frame, use_frame};

/// Sends prompts. What goes wrong shows as a toast.
#[derive(Clone, PartialEq)]
pub struct PromptSender(Frame);

impl PromptSender {
    #[must_use]
    pub const fn new(frame: Frame) -> Self {
        Self(frame)
    }

    /// To the agent of a task. One that has no agent gets it with its next.
    pub fn to_task(&self, task_id: &str, prompt_id: &str, project_id: Option<&str>) {
        let frame = self.0.clone();
        let answer = frame.ask(tasks::SendBoardPrompt {
            task_id: task_id.to_owned(),
            prompt_id: prompt_id.to_owned(),
            project_id: project_id.map(str::to_owned),
        });
        let work = async move {
            match answer.await {
                Ok(result) if result.outcome == BoardPromptSendResultOutcome::Held => {
                    let title = t!("Held for the next agent");
                    let message = t!("This task's next agent gets the prompt first.");
                    frame
                        .host
                        .add_toast(NewToast::timed(ToastVariant::Info, title, message));
                }
                Ok(_) => {}
                Err(error) => failed(&frame, &error),
            }
        };
        drop(start(|rest| self.0.host.spawn(rest), work));
    }

    pub fn to_command_terminal(&self, session_id: &str, prompt_id: &str) {
        let frame = self.0.clone();
        let answer = frame.ask(sessions::SendBoardPrompt {
            session_id: session_id.to_owned(),
            prompt_id: prompt_id.to_owned(),
        });
        let work = async move {
            if let Err(error) = answer.await {
                failed(&frame, &error);
            }
        };
        drop(start(|rest| self.0.host.spawn(rest), work));
    }
}

fn failed(frame: &Frame, error: &CaughtError) {
    let failure = ipc_failure_toast_fields(error);
    let title = t!("Couldn't send the prompt");
    frame.host.add_toast(NewToast {
        reported: failure.reported,
        ..NewToast::timed(ToastVariant::Error, title, failure.message)
    });
}

#[must_use]
pub fn use_prompt_sender() -> PromptSender {
    PromptSender::new(use_frame())
}
