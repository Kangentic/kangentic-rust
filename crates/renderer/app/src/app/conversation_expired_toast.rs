//! Tells of the conversations a project's agents had to start over: `lib/conversation-expired-toast.ts`.

use std::rc::Rc;

use kangentic_i18n::t;
use kangentic_shared_types::{ConversationExpiredNotice, Number};
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Running, start};

use crate::app::conversation_expired::describe_conversation_expired;
use kangentic_ui_hooks::window::{Answer, HooksWindow};

const TOAST_MS: u32 = 12_000;

pub trait ConversationExpiredWindow: HooksWindow {
    /// `tasks.takeConversationExpired`. The main process gives each notice once.
    fn take_conversation_expired(&self, project_id: &str)
    -> Answer<Vec<ConversationExpiredNotice>>;
}

/// Shows a toast for each notice the main process holds for a project. Call it when the project becomes the
/// open one, and when the main process says that there is a new notice.
pub fn show_conversation_expired_notices(
    window: &Rc<dyn ConversationExpiredWindow>,
    project_id: &str,
) -> Running<()> {
    let (window, project_id) = (Rc::clone(window), project_id.to_owned());
    let spawns = Rc::clone(&window);
    start(move |rest| spawns.spawn(rest), async move {
        let notices = match window.take_conversation_expired(&project_id).await {
            Ok(notices) => notices,
            Err(error) => {
                tracing::warn!(
                    "[CONVERSATION-EXPIRED] Could not take queued notices: {}",
                    error.message
                );
                return;
            }
        };
        // The user may have gone to another board, where these tasks are not.
        if window.current_project_id().as_deref() != Some(&*project_id) {
            return;
        }
        for notice in notices {
            let message = describe_conversation_expired(&notice, &window.local_time());
            let opens = Rc::clone(&window);
            window.add_toast(NewToast {
                stay: ToastStay::Timed {
                    duration_ms: Some(Number::from(TOAST_MS)),
                },
                on_open: Some(Callback::new(move || {
                    opens.open_task(&notice.project_id, &notice.task_id);
                })),
                ..NewToast::timed(ToastVariant::Info, t!("New conversation"), message)
            });
        }
    })
}
