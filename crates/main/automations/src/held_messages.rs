//! Messages for a task whose agent cannot take them yet: `src/main/held-messages/`. They wait in the project's
//! database, and go out with the next agent's first message or into a running one.

pub mod changes_comments;
mod claim;
pub(super) mod column_message;
mod edit_note;
mod events;
pub(super) mod move_message_outcome;
mod send_target;
pub(super) mod sent_message_runs;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use kangentic_database::Stamps;
use kangentic_db_repositories::{
    HeldMessageCaller, HeldSessionMessage, SentSessionMessageRepository, SwimlaneRepository,
    TaskRepository,
};
use kangentic_pty_lifecycle::terminal_submit::CommandVerifier;
use kangentic_shared_content::artifacts::design_guide_block::with_one_guide;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, SwimlaneRole};
use kangentic_workflows::app::Databases;

use crate::app::{Failure, InjectionReport, Reports};
use crate::held_messages::move_message_outcome::MoveMessageOutcome;
use crate::turn_end::turn_app::{AgentSessions, MessageRules, OnReport, PromptVariables};
use crate::turn_end::{AgentMessages, BackgroundPaste, PasteSource, RecapTurns, short};

pub use claim::HeldClaim;
pub use send_target::{AGENT_STARTING_REFUSAL, TaskSendTarget, task_send_target};

const SOURCE: &str = "held_messages";

/// `HoldOutcome`
#[derive(Debug, Clone, PartialEq)]
pub enum HoldOutcome {
    Held { display_id: Number, row_id: String },
    Refused { error: String },
}

/// `HoldTaskMessageInput`
#[derive(Debug, Clone, Default)]
pub struct HoldTaskMessage {
    pub project_id: String,
    pub task_id: String,
    pub message: String,
    pub caller: HeldMessageCaller,
    /// It has template words that are filled in when it is sent.
    pub template: bool,
    /// A person sent it to this session.
    pub sent_to_session: Option<String>,
}

/// The last check before a message is held. It answers why not.
pub type Admit<'a> = &'a dyn Fn() -> Option<String>;

/// `OpeningMessage`: what an agent starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpeningMessage {
    pub prompt: Option<String>,
    /// The held text goes out after the first turn, and is not in the prompt.
    pub is_held_after_turn: bool,
}

/// What an agent that starts is still owed.
pub struct OpeningRemainder {
    pub task_id: String,
    pub session_id: String,
    /// The part of the prompt that its command line did not carry.
    pub unsent_prompt: Option<String>,
    pub held: Option<Rc<HeldClaim>>,
    pub is_held_in_prompt: bool,
    pub is_held_after_turn: bool,
    pub verifier: Option<CommandVerifier>,
    pub on_report: Option<OnReport>,
}

/// Hears the session and the rows of a held message whose Enter was pressed.
pub type OnHeldPasteEntered = Rc<dyn Fn(&str, &[String])>;

/// The parts of the app that held messages need.
#[derive(Clone)]
pub struct HeldParts {
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
    pub variables: Rc<dyn PromptVariables>,
    pub reports: Rc<dyn Reports>,
    pub messages: Rc<AgentMessages>,
    pub recaps: Rc<RecapTurns>,
}

/// The held messages of every task, and those on their way.
pub struct HeldMessages {
    pub(crate) parts: HeldParts,
    claimed: RefCell<HashMap<String, HashSet<String>>>,
    /// Claims that go with a session that waits for its turn, by session.
    pending_rides: RefCell<HashMap<String, Rc<HeldClaim>>>,
    /// Claims that go with an agent that starts, by session.
    launch_rides: RefCell<HashMap<String, Rc<HeldClaim>>>,
    deferred_to_turn_end: RefCell<HashSet<String>>,
    woken_by_person: RefCell<HashSet<String>>,
    seen_running: RefCell<HashSet<String>>,
    listeners: RefCell<Vec<(u64, OnHeldPasteEntered)>>,
    next_listener: Cell<u64>,
}

impl HeldMessages {
    #[must_use]
    pub fn new(parts: HeldParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            claimed: RefCell::default(),
            pending_rides: RefCell::default(),
            launch_rides: RefCell::default(),
            deferred_to_turn_end: RefCell::default(),
            woken_by_person: RefCell::default(),
            seen_running: RefCell::default(),
            listeners: RefCell::default(),
            next_listener: Cell::default(),
        })
    }

    fn sessions(&self) -> &dyn AgentSessions {
        &*self.parts.messages.parts.sessions
    }

    fn rules(&self) -> &dyn MessageRules {
        &*self.parts.messages.parts.rules
    }

    /// `onHeldPasteEntered`. The answer takes the listener away.
    pub fn on_paste_entered(
        self: &Rc<Self>,
        listener: OnHeldPasteEntered,
    ) -> impl FnOnce() + 'static {
        let id = self.next_listener.get();
        self.next_listener.set(id + 1);
        self.listeners.borrow_mut().push((id, listener));
        let held = Rc::downgrade(self);
        move || {
            if let Some(held) = held.upgrade() {
                held.listeners
                    .borrow_mut()
                    .retain(|(other, _)| *other != id);
            }
        }
    }

    fn paste_entered(&self, session_id: &str, row_ids: &[String]) {
        let listeners = self.listeners.borrow().clone();
        for (_, listener) in listeners {
            listener(session_id, row_ids);
        }
    }

    /// `holdTaskMessage`. A task whose agent can take it gets it at once.
    ///
    /// # Errors
    /// When the project's database refuses.
    pub fn hold(
        self: &Rc<Self>,
        input: &HoldTaskMessage,
        admit: Option<Admit<'_>>,
    ) -> Result<HoldOutcome, Failure> {
        let refused = |error: String| Ok(HoldOutcome::Refused { error });
        let connection = self.parts.databases.get(&input.project_id)?;
        let stamps = &*self.parts.stamps;
        let Some(task) = TaskRepository::new(&connection, stamps).get_by_id(&input.task_id)? else {
            return refused(format!("No task found for \"{}\".", input.task_id));
        };
        let number = task.display_id;
        let column = SwimlaneRepository::new(&connection, stamps).get_by_id(&task.swimlane_id)?;
        let is_done = column.is_some_and(|column| column.role == Some(SwimlaneRole::Done.into()));
        if task.archived_at.is_some() || is_done {
            return refused(format!(
                "Task #{number} is in Done, where no agent runs, so nothing is held for it. Move it out of Done first."
            ));
        }
        let (length, longest) = (js::length(&input.message), self.rules().longest_message());
        if length > longest {
            return refused(format!(
                "The message is {length} characters; a held message can be at most {longest}."
            ));
        }
        if let Some(error) = admit.and_then(|admit| admit()) {
            return refused(error);
        }
        let row = SentSessionMessageRepository::new(&connection, stamps).insert_held(
            &task.id,
            &input.caller,
            &input.message,
            input.template,
        )?;
        drop(connection);
        tracing::info!(
            "[held-messages] Held a message for task {} (#{number})",
            short(&task.id)
        );
        self.hand_over(
            &input.project_id,
            &task.id,
            input.sent_to_session.as_deref(),
        );
        Ok(HoldOutcome::Held {
            display_id: number,
            row_id: row.id,
        })
    }

    /// `holdMoveMessage`: holds the message a row sent along with a move, and says what came of it.
    pub fn hold_move_message(
        self: &Rc<Self>,
        project_id: &str,
        task_id: &str,
        message: &str,
    ) -> MoveMessageOutcome {
        let input = HoldTaskMessage {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            message: message.to_owned(),
            ..HoldTaskMessage::default()
        };
        match self.hold(&input, None) {
            Ok(HoldOutcome::Held { .. }) => MoveMessageOutcome::Held,
            Ok(HoldOutcome::Refused { error }) => MoveMessageOutcome::NotHeld { reason: error },
            Err(error) => MoveMessageOutcome::NotHeld {
                reason: error.to_string(),
            },
        }
    }

    /// `handOverHeldMessages`
    pub fn hand_over(
        self: &Rc<Self>,
        project_id: &str,
        task_id: &str,
        sent_to_session: Option<&str>,
    ) {
        if let Some(session_id) = sent_to_session {
            self.woken_by_person
                .borrow_mut()
                .insert(session_id.to_owned());
        }
        self.flush(project_id, task_id, false);
    }

    /// `formatHeldMessages`
    #[must_use]
    pub fn format(&self, mut messages: Vec<String>) -> String {
        if messages.len() == 1 {
            return messages.remove(0);
        }
        let messages = with_one_guide(&messages);
        let numbered = messages.iter().enumerate();
        let numbered: Vec<String> = numbered
            .map(|(index, message)| format!("{}. {message}", index + 1))
            .collect();
        numbered.join("\n\n")
    }

    /// `composeOpeningMessage`
    #[must_use]
    pub fn compose_opening(&self, lead: Option<&str>, held_text: Option<&str>) -> OpeningMessage {
        let lead = lead.filter(|lead| !js::trim(lead).is_empty());
        let held_text = held_text.filter(|text| !text.is_empty());
        let (prompt, is_held_after_turn) = match (lead, held_text) {
            (Some(lead), Some(_)) if self.rules().is_slash_command(lead) => {
                (Some(lead.to_owned()), true)
            }
            (Some(lead), Some(held)) => (Some(format!("{lead}\n\n{held}")), false),
            (lead, held) => (lead.or(held).map(str::to_owned), false),
        };
        OpeningMessage {
            prompt,
            is_held_after_turn,
        }
    }

    /// `hasHeldDeliveryPending`
    #[must_use]
    pub fn has_delivery_pending(&self, session_id: &str, task_id: Option<&str>) -> bool {
        self.pending_rides.borrow().contains_key(session_id)
            || self.launch_rides.borrow().contains_key(session_id)
            || self.deferred_to_turn_end.borrow().contains(session_id)
            || task_id.is_some_and(|task_id| self.claimed.borrow().contains_key(task_id))
    }

    /// `isHeldRowClaimed`: the message is on its way.
    #[must_use]
    pub fn is_row_claimed(&self, task_id: &str, row_id: &str) -> bool {
        let claimed = self.claimed.borrow();
        claimed
            .get(task_id)
            .is_some_and(|rows| rows.contains(row_id))
    }

    fn texts(&self, project_id: &str, task_id: &str, rows: &[HeldSessionMessage]) -> Vec<String> {
        let as_written = || rows.iter().map(|row| row.message.message.clone()).collect();
        if !rows.iter().any(|row| row.template) {
            return as_written();
        }
        let read = || -> Result<_, Failure> {
            let connection = self.parts.databases.get(project_id)?;
            let task = TaskRepository::new(&connection, &*self.parts.stamps).get_by_id(task_id)?;
            task.map(|task| self.parts.variables.for_task(project_id, &task))
                .transpose()
        };
        match read() {
            Ok(None) => as_written(),
            Ok(Some(variables)) => {
                let texts = rows.iter().map(|row| {
                    let text = &row.message.message;
                    if row.template {
                        kangentic_agent_launch::prompt::interpolate_task_template(text, &variables)
                    } else {
                        text.clone()
                    }
                });
                texts.collect()
            }
            Err(error) => {
                tracing::error!(
                    "[held-messages] Could not resolve a held prompt's variables for task {}: {error}",
                    short(task_id)
                );
                self.report("template", &*error);
                as_written()
            }
        }
    }

    fn report(&self, stage: &str, error: &(dyn std::error::Error + 'static)) {
        self.parts
            .reports
            .report(SOURCE, error, &[("stage", stage)], &[]);
    }

    /// `holdUndeliveredOpening`: keeps the first message of an agent that never started. `project_id` is the
    /// open project when the caller has none.
    pub fn hold_undelivered_opening(
        self: &Rc<Self>,
        project_id: Option<&str>,
        task_id: &str,
        message: &str,
        report: &InjectionReport,
        has_task_stayed: bool,
    ) -> Result<(), Failure> {
        let Some(project_id) = project_id.filter(|project_id| !project_id.is_empty()) else {
            return Ok(());
        };
        if !has_task_stayed
            || report.may_have_reached_agent
            || !self.sessions().is_agent_starting(&report.session_id)
        {
            return Ok(());
        }
        let input = HoldTaskMessage {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            message: message.to_owned(),
            ..HoldTaskMessage::default()
        };
        if let HoldOutcome::Refused { error } = self.hold(&input, None)? {
            tracing::warn!("[held-messages] A failed launch's opening was not held: {error}");
        }
        Ok(())
    }

    /// `clearHeldMessages`
    pub fn clear(&self, project_id: &str, task_id: &str) {
        self.claimed.borrow_mut().remove(task_id);
        let clear = || -> Result<usize, Failure> {
            let connection = self.parts.databases.get(project_id)?;
            let messages = SentSessionMessageRepository::new(&connection, &*self.parts.stamps);
            Ok(messages.mark_cleared_for_task(task_id)?)
        };
        let task = short(task_id);
        match clear() {
            Ok(0) => {}
            Ok(cleared) => {
                tracing::info!("[held-messages] Cleared {cleared} held message(s) for task {task}");
            }
            Err(error) => {
                tracing::error!(
                    "[held-messages] Could not clear the held messages of task {task}: {error}"
                );
            }
        }
    }

    /// `flushHeldIfLive`: gives the held messages of a task to its agent, when that can take them.
    pub fn flush(self: &Rc<Self>, project_id: &str, task_id: &str, accept_held: bool) {
        let sessions = self.sessions();
        let Some(session) = sessions.find_live_by_task(task_id) else {
            return;
        };
        if session.transient == Some(true) || !sessions.is_writable(&session.id) {
            return;
        }
        let is_held_back = self.parts.recaps.is_expired(&session.id)
            || self.deferred_to_turn_end.borrow().contains(&session.id);
        if is_held_back && !self.woken_by_person.borrow().contains(&session.id) {
            return;
        }
        let Some(claim) = self.claim(project_id, task_id) else {
            return;
        };
        self.woken_by_person.borrow_mut().remove(&session.id);
        tracing::info!(
            "[held-messages] Handing {} held message(s) to the live agent of task {}",
            claim.ids().len(),
            short(task_id)
        );
        self.paste(&claim, session.id, accept_held, false);
    }

    /// `pasteHeldAfterTurn`
    pub fn paste_after_turn(self: &Rc<Self>, claim: &Rc<HeldClaim>, session_id: &str) {
        self.paste(claim, session_id.to_owned(), false, true);
    }

    fn paste(
        self: &Rc<Self>,
        claim: &Rc<HeldClaim>,
        session_id: String,
        accept_held: bool,
        flush_on_release: bool,
    ) {
        let (held, entered, entered_session) = (self.clone(), claim.clone(), session_id.clone());
        let settled = claim.clone();
        self.parts.messages.paste_in_background(BackgroundPaste {
            task_id: claim.task_id().to_owned(),
            session_id,
            message: claim.text().to_owned(),
            on_outcome: Box::new(move |report| {
                settled.settle_from_report(report, flush_on_release)
            }),
            accept_held,
            into_running_turn: false,
            source: PasteSource::HeldMessage,
            on_entered: Some(Box::new(move || {
                held.paste_entered(&entered_session, entered.ids());
            })),
        });
    }

    /// `deferHeldUntilTurnEnd`
    pub fn defer_until_turn_end(&self, session_id: &str) {
        self.deferred_to_turn_end
            .borrow_mut()
            .insert(session_id.to_owned());
    }
}

impl fmt::Debug for HeldMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HeldMessages")
            .finish_non_exhaustive()
    }
}
