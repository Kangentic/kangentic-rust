//! The real app behind the traits of [`phone_tasks`](crate::phone_tasks). Nothing is decided here.

use std::rc::Rc;

use futures_util::FutureExt;
use kangentic_agent_common::agent::cli_target::{CliPlace, cli_path_for_target, place_from_stored};
use kangentic_agent_common::platform::Platform;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::mobile_bridge::uploads::paste::{
    PastePlace, PasteSessions, Pasting, SessionPathContext,
};
use kangentic_analytics_push::outside::BoxError;
use kangentic_app_services::app::OpenProject;
use kangentic_automations::held_messages::{HeldMessages, HoldOutcome, HoldTaskMessage};
use kangentic_pty_lifecycle::terminal_submit::{TerminalSubmit, TypedOrigin};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_pty_sessions::typing::paste_engine::{PasteEngine, PasteOnlyOptions, PasteOptions};
use kangentic_shared_types::{PastedImageCapability, StoredCliTarget};
use kangentic_tool_commands::CommandContext;
use kangentic_workflow_core::agent_app::Background;
use tokio::sync::oneshot;

use crate::app::Asked;
use crate::home::Home;
use crate::phone_tasks::{Held, MessageToHold, PhoneMessages, PhoneTools, ToolCall, ToolRun, Work};

/// Who types, for the log of the terminal.
const SOURCE: &str = "mobile-bridge";

pub struct DesktopMessages {
    pub held: Rc<HeldMessages>,
    pub terminal: Rc<TerminalSubmit<PasteEngine>>,
}

impl PhoneMessages for DesktopMessages {
    fn hold(&self, message: MessageToHold) -> Asked<Held> {
        let message = HoldTaskMessage {
            project_id: message.project_id,
            task_id: message.task_id,
            message: message.text,
            sent_to_session: message.sent_to_session,
            ..HoldTaskMessage::default()
        };
        Ok(match self.held.hold(&message, None)? {
            HoldOutcome::Held { .. } => Held::Kept,
            HoldOutcome::Refused { error } => Held::Refused { error },
        })
    }

    fn submit(&self, session_id: &str, text: &str, leading_packets: Vec<String>) -> Work<()> {
        let terminal = Rc::clone(&self.terminal);
        let (session_id, text) = (session_id.to_owned(), text.to_owned());
        let options = PasteOptions {
            source: Some(SOURCE.to_owned()),
            leading_packets,
            ..PasteOptions::default()
        };
        async move {
            let submitted = terminal.submit_content(&session_id, &text, TypedOrigin::Person, options);
            Ok(submitted.await.map_err(Caught::from)?)
        }
        .boxed_local()
    }
}

/// What the app knows of an agent by its name: what its CLI does with a pasted image.
pub type PastedImagesOf = Box<dyn Fn(&str) -> Option<PastedImageCapability>>;

struct PasteParts {
    sessions: Rc<SessionManager>,
    terminal: Rc<TerminalSubmit<PasteEngine>>,
    pasted_images_of: PastedImagesOf,
    background: Rc<dyn Background>,
}

/// The sessions, for the upload code, which runs on any thread.
pub struct DesktopPaste {
    home: Home<PasteParts>,
    /// The handle does not keep them alive, so whoever makes this does.
    _parts: PartsKept,
}

/// Holds the parts on their own thread until the last handle is gone.
struct PartsKept(
    #[expect(dead_code, reason = "dropping it ends the work that holds the parts")] oneshot::Sender<()>,
);

impl DesktopPaste {
    /// Call it on the thread of the sessions.
    #[must_use]
    pub fn new(
        sessions: Rc<SessionManager>,
        terminal: Rc<TerminalSubmit<PasteEngine>>,
        pasted_images_of: PastedImagesOf,
        background: Rc<dyn Background>,
    ) -> Self {
        let runs = Rc::clone(&background);
        let parts = Rc::new(PasteParts {
            sessions,
            terminal,
            pasted_images_of,
            background,
        });
        let home = Home::new(&parts, &*runs);
        let (kept, dropped) = oneshot::channel();
        runs.spawn(
            async move {
                // It never gets a message, only its end.
                dropped.await.ok();
                drop(parts);
            }
            .boxed_local(),
        );
        Self {
            home,
            _parts: PartsKept(kept),
        }
    }
}

impl PasteSessions for DesktopPaste {
    fn permission_prompt_open(&self, session_id: &str) -> bool {
        let session_id = session_id.to_owned();
        let asked = self
            .home
            .ask(move |parts| parts.sessions.permission_prompt_open(&session_id));
        asked.unwrap_or(false)
    }

    fn bracketed_paste_mode(&self, session_id: &str) -> Option<bool> {
        let session_id = session_id.to_owned();
        self.home
            .ask(move |parts| parts.sessions.bracketed_paste_mode(&session_id))?
    }

    fn path_context(&self, session_id: &str) -> Option<SessionPathContext> {
        let session_id = session_id.to_owned();
        self.home.ask(move |parts| {
            let context = parts.sessions.path_context(&session_id)?;
            Some(SessionPathContext {
                shell: context.shell,
                cli_target: context.cli_target,
            })
        })?
    }

    fn pasted_images(&self, session_id: &str) -> Option<PastedImageCapability> {
        let session_id = session_id.to_owned();
        self.home.ask(move |parts| {
            let agent = parts.sessions.sessions().session_agent_name(&session_id)?;
            (parts.pasted_images_of)(&agent)
        })?
    }

    fn place_from_stored(&self, target: &StoredCliTarget) -> Option<PastePlace> {
        Some(match place_from_stored(target)? {
            CliPlace::Ssh(place) => PastePlace::Ssh {
                shell_name: place.shell_name,
            },
            CliPlace::Wsl(_) => PastePlace::Wsl,
        })
    }

    fn path_in_wsl(&self, local_path: &str, target: &StoredCliTarget) -> String {
        cli_path_for_target(
            local_path,
            place_from_stored(target).as_ref(),
            Platform::current(),
        )
    }

    fn paste_content(&self, session_id: &str, packets: Vec<String>) -> Pasting {
        let session_id = session_id.to_owned();
        let (end, ended) = oneshot::channel();
        let asked = self.home.ask(move |parts| {
            let terminal = Rc::clone(&parts.terminal);
            parts.background.spawn(
                async move {
                    let options = PasteOnlyOptions {
                        source: Some(SOURCE.to_owned()),
                        ..PasteOnlyOptions::default()
                    };
                    let pasted = terminal.paste_content(&session_id, &packets, options).await;
                    // Nobody waits for it when the phone's request is gone.
                    end.send(pasted.map_err(Caught::from)).ok();
                }
                .boxed_local(),
            );
        });
        Box::pin(async move {
            if asked.is_none() {
                return Err(BoxError::from("the app is closing"));
            }
            Ok(ended.await??)
        })
    }
}

/// `buildCommandContextForProject`: what a tool gets to work with, or `None` when there is no such project.
pub type ContextOf = Box<dyn Fn(&str) -> Asked<Option<CommandContext>>>;

pub struct DesktopTools {
    pub open: Rc<dyn OpenProject>,
    pub context_of: ContextOf,
}

impl PhoneTools for DesktopTools {
    fn open_project(&self) -> Option<String> {
        self.open.id()
    }

    fn of_project(&self, project_id: &str) -> Asked<Option<ToolRun>> {
        let Some(mut context) = (self.context_of)(project_id)? else {
            return Ok(None);
        };
        let run = move |call: ToolCall| -> Work<_> {
            context.caller.is_phone = true;
            context.caller.staged_attachments = call.attachments.into();
            async move {
                match kangentic_tool_commands::run(&call.tool, &call.params, &context).await {
                    Some(response) => Ok(response?),
                    // The list of what a phone may use has only commands that are there.
                    None => Err(Caught::named("TypeError", "commandHandlers[tool] is not a function").into()),
                }
            }
            .boxed_local()
        };
        Ok(Some(Box::new(run)))
    }
}
