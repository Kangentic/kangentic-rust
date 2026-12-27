//! `transient-sessions.ts` and `command-terminal-restore.ts`: the Command Terminals, which are agents that work in a
//! project's folder and on no task. How one starts, starts again in its slot, and comes back after a restart.

mod checkout;
mod messages;
mod parts;
mod ready;
mod restart;
mod restore;
mod slots;
mod start;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::rc::Rc;

use kangentic_shared_domain::command_terminal::{
    COMMAND_TERMINAL_SLOT_TAKEN_ERROR_NAME, MAX_COMMAND_TERMINALS, command_terminal_title,
};

pub use self::checkout::{AppGit, StartCheckout, StartGit};
pub use self::parts::{
    CliSearch, CommandTerminalParts, CommandTerminalSessions, LinkListener, LostTerminalReaps,
    OpeningPrompts, SavedPrompts, TerminalAgent, TerminalAgents, TerminalClis,
};
use self::ready::ReadyStart;
pub use self::restart::{EndedForRestart, StartAgainOptions, StartedAgain, TerminalRestartEnd};
pub use self::restore::LostCommandTerminal;
use self::restore::{LostRestores, Passes};
pub use self::slots::{CommandTerminalSlots, SlotReservation};
pub use self::start::{CommandTerminalRestoreStart, StartCommandTerminalInput};

/// `CommandTerminalStartError`: why a Command Terminal does not start. A phone is told by its code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandTerminalStartError {
    #[error("Cannot spawn transient session: project not found")]
    UnknownProject,
    #[error("This project already has {MAX_COMMAND_TERMINALS} Command Terminals running.")]
    Limit,
    /// Another terminal has the slot that a window asked for.
    #[error("{} is already running.", command_terminal_title(Some(.0)).english())]
    SlotTaken(String),
    /// The shell did not start.
    #[error("{0}")]
    SpawnFailed(String),
    /// There is no such conversation, or its agent cannot go on with it.
    #[error("{0}")]
    ConversationGone(&'static str),
    /// Another terminal has the conversation, or is about to.
    #[error("That conversation is already open in another terminal.")]
    ConversationOpen,
}

impl CommandTerminalStartError {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnknownProject => "unknown-project",
            Self::Limit => "command-terminal-limit",
            Self::SlotTaken(_) => "slot-taken",
            Self::SpawnFailed(_) => "spawn-failed",
            Self::ConversationGone(_) => "conversation-gone",
            Self::ConversationOpen => "conversation-open",
        }
    }

    /// The name the original's class has. A window knows by it that it may ask for the next slot.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::SlotTaken(_) => COMMAND_TERMINAL_SLOT_TAKEN_ERROR_NAME,
            _ => "CommandTerminalStartError",
        }
    }
}

/// What the original throws as a plain `Error`.
#[derive(Debug, thiserror::Error)]
pub enum CommandTerminalError {
    #[error("Not a Command Terminal slot: {0}")]
    NotASlot(String),
    #[error("No agent adapter registered for \"{0}\"")]
    NoAdapter(String),
    #[error("Not a Command Terminal session")]
    NotCommandTerminal,
}

/// The code of a refused start, for a line in the log. `other` says what stands for any other error.
fn code_or(error: &(dyn Error + 'static), other: impl FnOnce() -> String) -> String {
    error
        .downcast_ref::<CommandTerminalStartError>()
        .map_or_else(other, |refused| refused.code().to_owned())
}

/// The Command Terminals of every project. The app has one.
pub struct CommandTerminals {
    parts: CommandTerminalParts,
    /// `movingCommandTerminals`: the terminals that a restart ended and starts again, and whether the user stopped
    /// them meanwhile.
    moving: RefCell<HashMap<String, Rc<Cell<bool>>>>,
    /// What each project's terminals of the last run came to.
    passes: Passes,
    /// The terminals that a lost pty host took down, while they come back.
    lost_restores: LostRestores,
    /// The shell that waits for the next terminal.
    ready: RefCell<Option<ReadyStart>>,
    is_making_ready: Cell<bool>,
    /// Counted, so that a shell that is still being made knows that its terminal has started.
    fresh_starts: Cell<u64>,
}

impl fmt::Debug for CommandTerminals {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminals")
            .field("moving", &self.moving)
            .finish_non_exhaustive()
    }
}

impl CommandTerminals {
    #[must_use]
    pub fn new(parts: CommandTerminalParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            moving: RefCell::default(),
            passes: RefCell::default(),
            lost_restores: RefCell::default(),
            ready: RefCell::default(),
            is_making_ready: Cell::default(),
            fresh_starts: Cell::default(),
        })
    }
}
