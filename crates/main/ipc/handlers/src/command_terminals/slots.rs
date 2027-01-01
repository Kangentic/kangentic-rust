//! The slots of a project's Command Terminals that a start holds until its terminal has a row.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use kangentic_ipc_task_lifecycle::command_terminals::command_terminal_browser::TerminalStarts;
use kangentic_shared_domain::command_terminal::{
    MAX_COMMAND_TERMINALS, command_terminal_slot_id, is_command_terminal_slot_id,
};
use kangentic_shared_domain::pty::PTY_HOST_LOST_EXIT_CODE;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{Session, SessionStatus};
use kangentic_workflows::agent::agent_app::Settings;

use super::{CommandTerminalError, CommandTerminalStartError};
use crate::app::Failure;

/// The slots that starts under way hold, and what is known of a terminal before one starts. The browsers' clean-up
/// asks it, and a start asks that clean-up, so this is made before both.
pub struct CommandTerminalSlots {
    settings: Rc<dyn Settings>,
    reserved: RefCell<HashMap<String, HashSet<String>>>,
}

impl fmt::Debug for CommandTerminalSlots {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalSlots")
            .field("reserved", &self.reserved)
            .finish_non_exhaustive()
    }
}

/// A slot that a start holds. It is given up once.
#[derive(Clone)]
pub struct SlotReservation {
    slots: Rc<CommandTerminalSlots>,
    project_id: String,
    pub(super) slot: String,
    is_released: Rc<Cell<bool>>,
}

impl fmt::Debug for SlotReservation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SlotReservation")
            .field("project_id", &self.project_id)
            .field("slot", &self.slot)
            .field("is_released", &self.is_released)
            .finish_non_exhaustive()
    }
}

impl SlotReservation {
    /// A start gives its slot up when its row holds it, and again at its end. By then the slot can be another
    /// start's.
    pub(super) fn release(&self) {
        if self.is_released.replace(true) {
            return;
        }
        let mut reserved = self.slots.reserved.borrow_mut();
        if let Some(of_project) = reserved.get_mut(&self.project_id) {
            of_project.remove(&self.slot);
            if of_project.is_empty() {
                reserved.remove(&self.project_id);
            }
        }
    }
}

impl CommandTerminalSlots {
    #[must_use]
    pub fn new(settings: Rc<dyn Settings>) -> Rc<Self> {
        Rc::new(Self {
            settings,
            reserved: RefCell::default(),
        })
    }

    /// `restoresEnabled`: whether the app brings terminals back at all.
    pub(super) fn restores(&self) -> bool {
        self.settings.global().agent.auto_resume_sessions_on_restart
    }

    /// `reserveCommandTerminalSlot`: a free slot of the project, or the one asked for. `on_host` are the slots of
    /// the terminals that a host still runs.
    pub(super) fn reserve(
        self: &Rc<Self>,
        sessions: &[Session],
        project_id: &str,
        requested: Option<&str>,
        on_host: impl IntoIterator<Item = String>,
    ) -> Result<SlotReservation, Failure> {
        if let Some(slot) = requested.filter(|slot| !is_command_terminal_slot_id(slot)) {
            return Err(CommandTerminalError::NotASlot(slot.to_owned()).into());
        }
        let mut occupied = self
            .reserved
            .borrow()
            .get(project_id)
            .cloned()
            .unwrap_or_default();
        occupied.extend(on_host);
        let mut unslotted = 0;
        for session in sessions {
            // A workflow's own agent is no Command Terminal, and holds no slot.
            if !is_command_terminal_session(session)
                || session.project_id != project_id
                || session.status == SessionStatus::Exited
            {
                continue;
            }
            match slot_of(session) {
                Some(slot) => {
                    occupied.insert(slot.to_owned());
                }
                None => unslotted += 1,
            }
        }
        if occupied.len() + unslotted >= usize::from(MAX_COMMAND_TERMINALS) {
            return Err(CommandTerminalStartError::Limit.into());
        }
        let slot = match requested {
            Some(slot) if occupied.contains(slot) => {
                return Err(CommandTerminalStartError::SlotTaken(slot.to_owned()).into());
            }
            Some(slot) => slot.to_owned(),
            None => (1..=MAX_COMMAND_TERMINALS)
                .map(command_terminal_slot_id)
                .find(|slot| !occupied.contains(slot))
                .ok_or(CommandTerminalStartError::Limit)?,
        };
        self.reserved
            .borrow_mut()
            .entry(project_id.to_owned())
            .or_default()
            .insert(slot.clone());
        Ok(SlotReservation {
            slots: self.clone(),
            project_id: project_id.to_owned(),
            slot,
            is_released: Rc::default(),
        })
    }
}

/// The slot a terminal's row names.
pub(super) fn slot_of(session: &Session) -> Option<&str> {
    let slot = session.command_terminal_slot.as_ref()?.as_deref();
    slot.filter(|slot| !slot.is_empty())
}

impl TerminalStarts for CommandTerminalSlots {
    /// `isRestorableAfterHostLoss`: a terminal that somebody used, that the pty host took down, and whose
    /// conversation can go on.
    fn will_restore(&self, session: &Session) -> bool {
        is_command_terminal_session(session)
            && session
                .exit_code
                .is_some_and(|code| code.as_i64() == Some(i64::from(PTY_HOST_LOST_EXIT_CODE)))
            && session
                .agent_session_id
                .as_ref()
                .is_some_and(|id| !id.is_empty())
            && session.has_user_input == Some(true)
            && self.restores()
    }

    /// `isCommandTerminalSlotStarting`
    fn is_slot_starting(&self, project_id: &str, slot: &str) -> bool {
        let reserved = self.reserved.borrow();
        reserved
            .get(project_id)
            .is_some_and(|slots| slots.contains(slot))
    }
}
