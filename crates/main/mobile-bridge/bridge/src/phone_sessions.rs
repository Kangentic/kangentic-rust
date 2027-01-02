//! The sessions, as the phone link sees them.

use std::any::Any;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_activity_tracking::OpenToolCall;
use kangentic_mobile_bridge_relay::push::notifier::PushActivitySnapshot;
use kangentic_protocol::events::payloads::PermissionWaitKind;
use kangentic_pty_host::protocol::{SeedFrame, WriteOrigin};
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_pty_sessions::events::Events;
use kangentic_pty_sessions::manager::{
    CommandTerminalEnd, EndCommandTerminal, MobileTerminals, SessionManager,
};
use kangentic_shared_types::{
    ActivityReason, ActivityState, PtyResizeOrigin, Session, SessionUsage, StoredCliTarget,
};

use crate::app::Asked;

/// A question of the agent that waits for the user.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenPrompt {
    /// The call the agent wants to make. An agent does not always say.
    pub awaited_tool_id: Option<String>,
}

/// What the phone link asks of the session manager.
pub trait PhoneSessions {
    /// A session the app holds, one that ended included until it is removed.
    fn session(&self, session_id: &str) -> Option<Session>;

    fn list(&self) -> Vec<Session>;

    /// The agent of a session.
    fn agent_name(&self, session_id: &str) -> Option<String>;

    /// Which install of its CLI a session runs. `None` for the one of this computer.
    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget>;

    /// Where the agent said its conversation is, as this computer reaches it.
    fn transcript_path(&self, session_id: &str) -> Option<String>;

    /// By session. One no phone may see is not in it.
    fn activities(&self) -> IndexMap<String, ActivityState>;

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason>;

    fn usage(&self, session_id: &str) -> Option<SessionUsage>;

    /// What the notifications go by.
    fn activity_snapshot(&self, session_id: &str) -> Option<PushActivitySnapshot>;

    /// Whom the terminals ask what the phones do with them.
    fn set_mobile_terminals(&self, terminals: Rc<dyn MobileTerminals>);

    fn open_prompt(&self, session_id: &str) -> Option<OpenPrompt>;

    /// A call of the agent that has not ended.
    fn open_tool_call(&self, session_id: &str, tool_id: &str) -> Option<OpenToolCall>;

    /// Milliseconds since 1970.
    fn last_user_input_at(&self, session_id: &str) -> Option<f64>;

    /// Whether the app is ending it. What it prints then is not for a phone.
    fn is_ending(&self, session_id: &str) -> bool;

    /// Ends a Command Terminal for good. The session of a task is left as it is.
    fn end_command_terminal(&self, session_id: &str) -> CommandTerminalEnd;

    fn is_writable(&self, session_id: &str) -> bool;

    /// Whether its terminal is there and its agent has not begun, so what is typed would be lost.
    fn is_agent_starting(&self, session_id: &str) -> bool;

    /// Writes as the user.
    fn write(&self, session_id: &str, data: &str);

    fn size(&self, session_id: &str) -> Option<Grid>;

    /// The last size the desktop gave the terminal.
    fn desktop_size(&self, session_id: &str) -> Option<Grid>;

    /// Whether the number of columns changed.
    fn resize(&self, session_id: &str, size: Grid, origin: PtyResizeOrigin) -> bool;

    /// A phone opened the terminal, so nobody on the desktop decides its size.
    fn park_size(&self, session_id: &str);

    /// The phone gave the size back.
    fn reconsider_size(&self, session_id: &str);

    /// Has the session's output told as `DataTap` for as long as the answer is kept.
    fn tap_output(&self, session_id: &str) -> Box<dyn Any>;

    /// The screen with `history` lines above it, and how much had been printed by then.
    fn seed_frame(
        &self,
        session_id: &str,
        history: Option<u32>,
    ) -> LocalBoxFuture<'static, Asked<SeedFrame>>;

    fn screen(&self, session_id: &str) -> LocalBoxFuture<'static, Asked<String>>;

    fn events(&self) -> &Events;
}

impl PhoneSessions for SessionManager {
    fn session(&self, session_id: &str) -> Option<Session> {
        self.sessions().session(session_id)
    }

    fn list(&self) -> Vec<Session> {
        self.sessions().list_sessions()
    }

    fn agent_name(&self, session_id: &str) -> Option<String> {
        self.sessions().session_agent_name(session_id)
    }

    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget> {
        Self::cli_target(self, session_id)
    }

    fn transcript_path(&self, session_id: &str) -> Option<String> {
        self.agent_reported_transcript_path(session_id)
    }

    fn activities(&self) -> IndexMap<String, ActivityState> {
        self.activity_cache()
    }

    fn activity_reason(&self, session_id: &str) -> Option<ActivityReason> {
        Self::activity_reason(self, session_id)
    }

    fn usage(&self, session_id: &str) -> Option<SessionUsage> {
        self.usage_cache().shift_remove(session_id)
    }

    fn activity_snapshot(&self, session_id: &str) -> Option<PushActivitySnapshot> {
        let snapshot = self.telemetry().activity_stats_snapshot(session_id)?;
        let kind = snapshot.permission_wait_kind;
        Some(PushActivitySnapshot {
            activity: snapshot.activity,
            permission_pending: snapshot.permission_pending,
            permission_wait_kind: kind
                .and_then(|kind| PermissionWaitKind::from_wire(kind.as_str())),
        })
    }

    fn set_mobile_terminals(&self, terminals: Rc<dyn MobileTerminals>) {
        Self::set_mobile_terminals(self, terminals);
    }

    fn open_prompt(&self, session_id: &str) -> Option<OpenPrompt> {
        let snapshot = self.telemetry().activity_stats_snapshot(session_id)?;
        snapshot.permission_pending.then_some(OpenPrompt {
            awaited_tool_id: snapshot.permission_awaited_tool_id,
        })
    }

    fn open_tool_call(&self, session_id: &str, tool_id: &str) -> Option<OpenToolCall> {
        let calls = self.telemetry().open_work(session_id).tool_calls;
        calls
            .into_iter()
            .find(|call| call.id.as_deref() == Some(tool_id))
    }

    fn last_user_input_at(&self, session_id: &str) -> Option<f64> {
        Self::last_user_input_at(self, session_id)
    }

    fn is_ending(&self, session_id: &str) -> bool {
        self.sessions().is_session_teardown_in_flight(session_id)
    }

    fn end_command_terminal(&self, session_id: &str) -> CommandTerminalEnd {
        Self::end_command_terminal(self, session_id, EndCommandTerminal::default())
    }

    fn is_writable(&self, session_id: &str) -> bool {
        Self::is_writable(self, session_id)
    }

    fn is_agent_starting(&self, session_id: &str) -> bool {
        self.agent_start_pending(session_id)
    }

    fn write(&self, session_id: &str, data: &str) {
        Self::write(self, session_id, data, WriteOrigin::User);
    }

    fn size(&self, session_id: &str) -> Option<Grid> {
        self.dimensions(session_id)
    }

    fn desktop_size(&self, session_id: &str) -> Option<Grid> {
        self.last_desktop_grid(session_id)
    }

    fn resize(&self, session_id: &str, size: Grid, origin: PtyResizeOrigin) -> bool {
        let (columns, rows) = (f64::from(size.cols), f64::from(size.rows));
        Self::resize(self, session_id, columns, rows, origin).cols_changed
    }

    fn park_size(&self, session_id: &str) {
        self.park_resting_grid_for_phone(session_id);
    }

    fn reconsider_size(&self, session_id: &str) {
        self.reconsider_grid_after_phone(session_id);
    }

    fn tap_output(&self, session_id: &str) -> Box<dyn Any> {
        Box::new(Self::tap_output(self, session_id))
    }

    fn seed_frame(
        &self,
        session_id: &str,
        history: Option<u32>,
    ) -> LocalBoxFuture<'static, Asked<SeedFrame>> {
        let asked = Self::seed_frame(self, session_id, history);
        async { Ok(asked.await?) }.boxed_local()
    }

    fn screen(&self, session_id: &str) -> LocalBoxFuture<'static, Asked<String>> {
        let asked = self.serialized_frame(session_id);
        async { Ok(asked.await?) }.boxed_local()
    }

    fn events(&self) -> &Events {
        Self::events(self)
    }
}
