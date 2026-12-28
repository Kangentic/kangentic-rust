//! A `runtime` put together from the functions of an agent's crate, as the object literal of the original is.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{ActivitySource, SessionParser};
use kangentic_agent_launch::conversation::session_start_of_line;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::{
    FolderScan, FolderScanDone, SessionIdStrategy,
};
use kangentic_pty_lifecycle::readers::session_history_reader::{
    HistoryLookup, HistoryParser, SessionHistoryHook,
};
use kangentic_pty_lifecycle::readers::status_file_reader::StatusFileHook;
use kangentic_pty_sessions::agent::{HookLoadQuery, LoginQuery, LongPaste, Look, StoreQuery};
use kangentic_shared_types::{
    SessionEvent, SessionIdHookLoadEvidence, SessionIdLoginEvidence, SessionIdStoreEvidence,
    SessionStartReport, SessionUsage,
};

use crate::folder_scan::ScanFolder;
use crate::runtime::AgentRuntime;

type Reads<Told> = fn(&str) -> Option<Told>;
/// Of the file now, the file before, and the time in milliseconds.
type ReadsChange = fn(&str, Option<&str>, f64) -> Option<Vec<SessionEvent>>;

/// `statusFile`
#[derive(Clone, Copy)]
pub(crate) struct StatusFile {
    /// `None` for an agent that writes no status.
    pub parse_status: Option<Reads<SessionUsage>>,
    pub parse_event: Reads<SessionEvent>,
    pub parse_status_events: Option<ReadsChange>,
    pub parse_session_start: Option<Reads<SessionStartReport>>,
}

impl StatusFile {
    /// One that only has events.
    pub(crate) const fn of_events(parse_event: Reads<SessionEvent>) -> Self {
        Self {
            parse_status: None,
            parse_event,
            parse_status_events: None,
            parse_session_start: None,
        }
    }
}

impl StatusFileHook for StatusFile {
    fn parse_status(&self, raw: &str) -> Result<Option<SessionUsage>, Caught> {
        Ok(self.parse_status.and_then(|parse| parse(raw)))
    }

    fn parse_event(&self, line: &str) -> Result<Option<SessionEvent>, Caught> {
        Ok((self.parse_event)(line))
    }

    fn parse_status_events(
        &self,
        raw: &str,
        previous_raw: Option<&str>,
        now_ms: f64,
    ) -> Result<Option<Vec<SessionEvent>>, Caught> {
        let parse = self.parse_status_events;
        Ok(parse.and_then(|parse| parse(raw, previous_raw, now_ms)))
    }
}

/// `sessionId`
#[derive(Clone, Default)]
pub(crate) struct SessionId {
    pub from_hook: Option<Reads<String>>,
    pub from_output: Option<Reads<String>>,
    pub from_filesystem: Option<ScanFolder>,
    pub filesystem_match_within_spawn_window: bool,
    pub conversation_starts_at_first_prompt: bool,
    pub follows_session_start_moves: bool,
    pub store_evidence: Option<Look<StoreQuery, SessionIdStoreEvidence>>,
    pub login_evidence: Option<Look<LoginQuery, SessionIdLoginEvidence>>,
    pub hook_load_evidence: Option<Look<HookLoadQuery, SessionIdHookLoadEvidence>>,
}

impl SessionIdStrategy for SessionId {
    fn reads_hook(&self) -> bool {
        self.from_hook.is_some()
    }

    fn reads_output(&self) -> bool {
        self.from_output.is_some()
    }

    fn find_in_output(&self, text: &str) -> Option<String> {
        self.from_output.and_then(|find| find(text))
    }

    fn scans_folder(&self) -> bool {
        self.from_filesystem.is_some()
    }

    fn scan_folder(&self, scan: FolderScan, done: FolderScanDone) {
        if let Some(start) = &self.from_filesystem {
            start(scan, done);
        }
    }

    fn filesystem_match_within_spawn_window(&self) -> bool {
        self.filesystem_match_within_spawn_window
    }

    fn conversation_starts_at_first_prompt(&self) -> bool {
        self.conversation_starts_at_first_prompt
    }
}

/// `sessionHistory`
#[derive(Clone)]
pub(crate) struct History {
    pub locate: Rc<dyn Fn(HistoryLookup) -> LocalBoxFuture<'static, Option<String>>>,
    /// Takes whether the agent's background commands are reported.
    pub parser: Rc<dyn Fn(bool) -> HistoryParser>,
    pub is_full_rewrite: bool,
    pub suppresses_output_guess: bool,
}

impl SessionHistoryHook for History {
    fn locate(
        &self,
        lookup: HistoryLookup,
    ) -> LocalBoxFuture<'static, Result<Option<String>, Caught>> {
        let locating = (self.locate)(lookup);
        Box::pin(async move { Ok(locating.await) })
    }

    fn parser(&self, reports_background_commands: bool) -> HistoryParser {
        (self.parser)(reports_background_commands)
    }

    fn is_full_rewrite(&self) -> bool {
        self.is_full_rewrite
    }
}

/// `runtime`. What an agent lacks stays as [`Runtime::of`] has it.
#[derive(Clone)]
pub(crate) struct Runtime {
    pub activity: ActivitySource,
    pub idle_prompt_ends_open_turn: bool,
    pub status_file: Option<StatusFile>,
    pub session_id: Option<SessionId>,
    pub history: Option<History>,
    pub stream_suppresses_output_guess: bool,
    pub records_every_turn: Option<fn(Option<&str>) -> bool>,
    pub long_paste_shown_as: Option<LongPaste>,
}

impl Runtime {
    pub(crate) const fn of(activity: ActivitySource) -> Self {
        Self {
            activity,
            idle_prompt_ends_open_turn: false,
            status_file: None,
            session_id: None,
            history: None,
            stream_suppresses_output_guess: true,
            records_every_turn: None,
            long_paste_shown_as: None,
        }
    }
}

impl AgentRuntime for Runtime {
    fn session_parser(&self) -> Rc<dyn SessionParser> {
        let session_id = self.session_id.as_ref();
        Rc::new(Telemetry {
            activity: self.activity,
            idle_prompt_ends_open_turn: self.idle_prompt_ends_open_turn,
            from_hook: session_id.and_then(|session_id| session_id.from_hook),
            follows_moves: session_id
                .is_some_and(|session_id| session_id.follows_session_start_moves),
            session_start: self.session_start_parser(),
        })
    }

    fn session_id(&self) -> Option<&dyn SessionIdStrategy> {
        self.session_id.as_ref().map(|session_id| session_id as _)
    }

    fn status_file(&self) -> Option<Rc<dyn StatusFileHook>> {
        self.status_file
            .map(|status_file| Rc::new(status_file) as _)
    }

    fn session_start_parser(&self) -> Option<Reads<SessionStartReport>> {
        self.status_file?.parse_session_start
    }

    fn session_history(&self) -> Option<Rc<dyn SessionHistoryHook>> {
        self.history.clone().map(|history| Rc::new(history) as _)
    }

    fn history_suppresses_output_guess(&self) -> bool {
        let history = self.history.as_ref();
        history.is_none_or(|history| history.suppresses_output_guess)
    }

    fn records_every_turn(&self, cli_version: Option<&str>) -> bool {
        self.records_every_turn
            .is_some_and(|records| records(cli_version))
    }

    fn stream_suppresses_output_guess(&self) -> bool {
        self.stream_suppresses_output_guess
    }

    fn session_id_store(&self) -> Option<Look<StoreQuery, SessionIdStoreEvidence>> {
        self.session_id.as_ref()?.store_evidence.clone()
    }

    fn session_id_login(&self) -> Option<Look<LoginQuery, SessionIdLoginEvidence>> {
        self.session_id.as_ref()?.login_evidence.clone()
    }

    fn session_id_hook_load(&self) -> Option<Look<HookLoadQuery, SessionIdHookLoadEvidence>> {
        self.session_id.as_ref()?.hook_load_evidence.clone()
    }

    fn long_paste_shown_as(&self) -> Option<LongPaste> {
        self.long_paste_shown_as.clone()
    }
}

/// The parts of a `runtime` that the telemetry reads.
struct Telemetry {
    activity: ActivitySource,
    idle_prompt_ends_open_turn: bool,
    from_hook: Option<Reads<String>>,
    follows_moves: bool,
    session_start: Option<Reads<SessionStartReport>>,
}

impl SessionParser for Telemetry {
    fn session_id_from_hook(&self, hook_context: &str) -> Option<String> {
        self.from_hook.and_then(|find| find(hook_context))
    }

    fn follows_session_start_moves(&self) -> bool {
        self.follows_moves
    }

    fn reads_session_start_hooks(&self) -> bool {
        self.session_start.is_some()
    }

    fn session_start_of_line(&self, line: &str) -> Option<SessionStartReport> {
        session_start_of_line(line, self.session_start?)
    }

    fn confirms_background_moves(&self) -> bool {
        false
    }

    fn activity_source(&self) -> Option<ActivitySource> {
        Some(self.activity)
    }

    fn idle_prompt_ends_open_turn(&self) -> bool {
        self.idle_prompt_ends_open_turn
    }
}

/// Evidence that is read from the disk, on a thread for that. `unknown` is what a failed read says.
pub(crate) fn look<Query: Send + 'static, Evidence: Send + Copy + 'static>(
    unknown: Evidence,
    read: impl Fn(Query) -> Evidence + Clone + Send + 'static,
) -> Look<Query, Evidence> {
    Rc::new(move |query| {
        let read = read.clone();
        let reading = tokio::task::spawn_blocking(move || read(query));
        Box::pin(async move { reading.await.unwrap_or(unknown) })
    })
}

/// A time of the sessions, as the crates of the agents take it.
pub(crate) fn whole_ms(time: Option<f64>) -> Option<i64> {
    time.map(|time| time as i64)
}
