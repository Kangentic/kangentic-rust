//! What the windows on this computer see of a session's terminal, and what they type into it.
//!
//! In the original each window has a port to the host. Here it joins the terminal through `core-link`, which holds
//! a program up while a window is behind, as the acknowledgements of the port do.
//!
//! What a session prints is added in the call that reads it into the session's screen. So the end of what was added
//! is the place a scrollback stands for, and a window that joins there misses nothing and gets nothing twice.

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_core_link::{OutputLimits, TerminalId, TerminalOutput, Terminals};
use kangentic_pty_output::buffer::grid::Grid;
use kangentic_pty_output::buffer::manager::{BufferManager, OutputListener};
use kangentic_pty_output::buffer::spawn_handoff::{find_spawn_handoff_clear, has_printable_output};
use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use super::Core;

/// Where a window joins a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalPlace {
    pub terminal: TerminalId,
    /// The first byte that the scrollback does not have.
    pub offset: u64,
}

/// What a window draws before it joins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSnapshot {
    pub data: String,
    /// `None` for a session that has had no terminal since the host started.
    pub place: Option<TerminalPlace>,
}

/// What a window types, one paste in one piece.
pub(crate) type Typed = mpsc::Receiver<Vec<u8>>;

/// The terminal of one spawn, as windows join it. It ends for them when the session is dropped or started again, not
/// when its program exits: the Reset terminal action still writes to the screen then.
pub(crate) struct ShownTerminal {
    id: TerminalId,
    pub output: Arc<TerminalOutput>,
    terminals: Arc<Terminals>,
}

impl ShownTerminal {
    pub(crate) fn open(terminals: &Arc<Terminals>) -> (Self, Typed) {
        let opened = terminals.open(OutputLimits::default());
        let shown = Self {
            id: opened.id,
            output: opened.output,
            terminals: Arc::clone(terminals),
        };
        (shown, opened.input)
    }

    pub(crate) fn place(&self) -> TerminalPlace {
        TerminalPlace {
            terminal: self.id,
            offset: self.output.offset(),
        }
    }
}

impl Drop for ShownTerminal {
    fn drop(&mut self) {
        self.terminals.forget(self.id);
    }
}

/// What the buffers put behind the clear that hands a new terminal over from its shell to the agent
/// (`PRE_TUI_SCROLLBACK_CLEAR`). It drops the lines above the screen, in the windows too.
const SCROLLBACK_CLEAR: &str = "\x1b[3J";

/// Lets the session's screen read `data`, and gives what the screen read. That is more than `data` when the
/// buffers added [`SCROLLBACK_CLEAR`], which only the length of what waits to be sent tells.
pub(super) fn read_into_screen<'data, G: Grid, L: OutputListener>(
    buffers: &mut BufferManager<G, L>,
    session_id: &str,
    data: &'data str,
    now: i64,
) -> Cow<'data, str> {
    let waiting = |buffers: &BufferManager<G, L>| {
        let stats = buffers.buffer_stats(session_id);
        stats.map_or(0, |stats| stats.pending)
    };
    let before = waiting(buffers);
    buffers.on_data(session_id, data, now);
    if waiting(buffers) - before <= js::length(data) {
        return Cow::Borrowed(data);
    }
    let ring = buffers.raw_scrollback(session_id, false);
    let end = handoff_end(ring.strip_suffix(data).unwrap_or_default(), data);
    let (shell, agent) = data.split_at(end);
    Cow::Owned([shell, SCROLLBACK_CLEAR, agent].concat())
}

/// The bytes of `data` up to the end of the clear, which may have begun at the end of what came `before`.
fn handoff_end(before: &str, data: &str) -> usize {
    let is_cut = |rest: &&str| rest[1..].chars().all(|unit| "[0123456789;?!".contains(unit));
    let cut = before.rfind('\x1b').map(|start| &before[start..]);
    let cut = cut.filter(is_cut).unwrap_or_default();
    let clear = find_spawn_handoff_clear(&format!("{cut}{data}"), has_printable_output(before));
    clear.map_or(0, |clear| clear.end.saturating_sub(cut.len()))
}

impl<G: Grid + 'static> Core<G> {
    /// Adds what the session's screen has just read. It goes to the terminal the session has now, whichever one
    /// printed it, because that is what the screen does.
    pub(super) fn show_in_windows(&self, session_id: &str, text: &str) {
        if let Some(session) = self.session(session_id)
            && let Some(shown) = &session.shown
        {
            shown.output.append(text.as_bytes());
        }
    }

    /// `resetTerminalModes(sessionId, keepInputModes)`. The buffers write the codes themselves, so they are read
    /// back from what the session has written.
    pub(super) fn reset_terminal_modes(&self, session_id: &str, keep_input_modes: bool) {
        let written = || {
            self.buffers
                .borrow()
                .seed_frame(session_id, Some(0))
                .barrier_offset
        };
        let before = written();
        self.with_buffers(|buffers, now| buffers.reset_terminal_modes(session_id, keep_input_modes, now));
        let units = written().saturating_sub(before);
        let codes = {
            let buffers = self.buffers.borrow();
            js::last_units(buffers.raw_scrollback(session_id, false), units).to_owned()
        };
        self.show_in_windows(session_id, &codes);
    }

    /// Types what the windows send, until the terminal is dropped.
    pub(super) fn take_typing(self: &Rc<Self>, session_id: &str, mut typed: Typed) {
        let core = Rc::downgrade(self);
        let session_id = session_id.to_owned();
        tokio::task::spawn_local(async move {
            while let Some(bytes) = typed.recv().await {
                let Some(core) = core.upgrade() else { return };
                core.write_user_input(&session_id, &String::from_utf8_lossy(&bytes));
            }
        });
    }

    /// `getScrollbackForRenderer(params)`, without a port: the scrollback and where to join.
    pub(crate) async fn snapshot(&self, session_id: &str, settle: bool) -> TerminalSnapshot {
        let data = self.scrollback(session_id, settle).await;
        // Nothing else runs between the two, so they are of the same moment.
        let session = self.session(session_id);
        let shown = session.as_ref().and_then(|session| session.shown.as_ref());
        TerminalSnapshot {
            data,
            place: shown.map(ShownTerminal::place),
        }
    }
}
