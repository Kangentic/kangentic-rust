//! What is kept for each session, as its start and its end call it.

use std::path::Path;
use std::rc::Rc;

use kangentic_activity_tracking::{CarriedTelemetry, SessionTelemetry, TraceRecorder};
use kangentic_shared_types::SessionUsagePatch;

use super::session_file_manager::SessionFileManager;
use super::session_id_manager::{SessionIdManager, SessionIdStart};
use crate::agent_parser::AgentParser;
use crate::readers::session_history_reader::{SessionHistoryAttach, SessionHistoryReader};
use crate::readers::short;
use crate::readers::status_file_reader::{StatusFileAttach, StatusFileReader};

/// The telemetry, the readers and the trackers of the sessions. [`LiveParts`] is the app's.
pub trait SessionParts {
    /// `is_turn_active`: the agent starts with a prompt to work on.
    fn init_telemetry(
        &self,
        session_id: &str,
        agent: Option<&dyn AgentParser>,
        is_turn_active: bool,
    );
    /// In place of [`Self::init_telemetry`], for a session that another app has followed until now.
    fn take_over_telemetry(
        &self,
        session_id: &str,
        agent: Option<&dyn AgentParser>,
        carried: CarriedTelemetry,
    );
    fn remove_telemetry(&self, session_id: &str);
    fn set_usage(&self, session_id: &str, usage: SessionUsagePatch);
    fn emit_session_end(&self, session_id: &str);
    /// The branch a `git push` that ran until the end was for. It is answered once.
    fn take_pushed_branch(&self, session_id: &str) -> Option<String>;
    fn has_pending_pull_request_command(&self, session_id: &str) -> bool;
    fn clear_pending_pull_request_command(&self, session_id: &str);

    fn init_ids(&self, start: SessionIdStart<'_>);
    fn remove_ids(&self, session_id: &str);
    fn clear_id_diagnostic(&self, session_id: &str);
    fn note_exited(&self, session_id: &str);

    fn register_files(&self, session_id: &str, status_output_path: Option<&str>);
    fn detach_files(&self, session_id: &str);
    fn detach_files_at_exit(&self, session_id: &str);
    fn remove_files(&self, session_id: &str);

    fn attach_status(&self, options: StatusFileAttach<'_>);
    fn flush_events(&self, session_id: &str);
    fn attach_history(&self, options: SessionHistoryAttach);

    /// The terminal host tracks the first output, so this goes to it.
    fn forget_first_output(&self, session_id: &str);

    /// `traceRecorder.setSessionDir(sessionId, directory)`
    fn trace_into(&self, session_id: &str, folder: &str);
    fn end_trace(&self, session_id: &str);
}

/// [`SessionParts`] of the running app.
pub struct LiveParts {
    pub telemetry: Rc<SessionTelemetry>,
    pub ids: Rc<SessionIdManager>,
    pub files: Rc<SessionFileManager>,
    pub status: Rc<StatusFileReader>,
    pub history: Rc<SessionHistoryReader>,
    pub traces: Rc<TraceRecorder>,
    /// `firstOutputTracker.removeSession(sessionId)`
    pub forget_first_output: Box<dyn Fn(&str)>,
}

impl SessionParts for LiveParts {
    fn init_telemetry(
        &self,
        session_id: &str,
        agent: Option<&dyn AgentParser>,
        is_turn_active: bool,
    ) {
        let parser = agent.and_then(AgentParser::session_parser);
        self.telemetry
            .init_session(session_id, parser, is_turn_active);
    }

    fn take_over_telemetry(
        &self,
        session_id: &str,
        agent: Option<&dyn AgentParser>,
        carried: CarriedTelemetry,
    ) {
        let parser = || agent.and_then(AgentParser::session_parser);
        if !self
            .telemetry
            .take_over_session(session_id, parser(), carried)
        {
            tracing::warn!(
                "[SESSION] what session {} did was not readable, so it counts as idle until its agent says more",
                short(session_id)
            );
            self.telemetry.init_session(session_id, parser(), false);
        }
    }

    fn remove_telemetry(&self, session_id: &str) {
        self.telemetry.remove_session(session_id);
    }

    fn set_usage(&self, session_id: &str, usage: SessionUsagePatch) {
        self.telemetry.set_session_usage(session_id, usage);
    }

    fn emit_session_end(&self, session_id: &str) {
        self.telemetry.emit_session_end(session_id);
    }

    fn take_pushed_branch(&self, session_id: &str) -> Option<String> {
        self.telemetry.take_pending_pushed_branch(session_id)
    }

    fn has_pending_pull_request_command(&self, session_id: &str) -> bool {
        self.telemetry.has_pending_pull_request_command(session_id)
    }

    fn clear_pending_pull_request_command(&self, session_id: &str) {
        self.telemetry
            .clear_pending_pull_request_command(session_id);
    }

    fn init_ids(&self, start: SessionIdStart<'_>) {
        self.ids.init(start);
    }

    fn remove_ids(&self, session_id: &str) {
        self.ids.remove_session(session_id);
    }

    fn clear_id_diagnostic(&self, session_id: &str) {
        self.ids.clear_diagnostic(session_id);
    }

    fn note_exited(&self, session_id: &str) {
        self.ids.note_exited(session_id);
    }

    fn register_files(&self, session_id: &str, status_output_path: Option<&str>) {
        self.files.register(session_id, status_output_path);
    }

    fn detach_files(&self, session_id: &str) {
        self.files.detach_preserving_files(session_id);
    }

    fn detach_files_at_exit(&self, session_id: &str) {
        self.files.detach_on_pty_exit(session_id);
    }

    fn remove_files(&self, session_id: &str) {
        self.files.remove_session(session_id);
    }

    fn attach_status(&self, options: StatusFileAttach<'_>) {
        self.status.attach(options);
    }

    fn flush_events(&self, session_id: &str) {
        self.status.flush_pending_events(session_id);
    }

    fn attach_history(&self, options: SessionHistoryAttach) {
        self.history.attach(options);
    }

    fn forget_first_output(&self, session_id: &str) {
        (self.forget_first_output)(session_id);
    }

    fn trace_into(&self, session_id: &str, folder: &str) {
        self.traces
            .set_session_folder(session_id, Path::new(folder));
    }

    fn end_trace(&self, session_id: &str) {
        self.traces.clear_session_folder(session_id);
    }
}
