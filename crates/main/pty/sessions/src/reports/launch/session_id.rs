//! An agent whose session id came late, or never.
//!
//! Without its id a session cannot be resumed. What is known when the wait passes is kept, and the report is
//! made at the outcome, when it is clear whether anything is wrong at all.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{SessionIdCaptureSource, TimerId};
use kangentic_agent_launch::hooks::HookNodeState;
use kangentic_agent_launch::launch::cli_version_tag;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ReportDetails, ReportLevel};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_pty_host::scheduling_gap::{GapMark, SchedulingGap};
use kangentic_pty_lifecycle::lifecycle::session_id_manager::{
    FolderScanOutcome, NeverSettledBy, SESSION_ID_CAPTURE_WINDOW_MS, SessionIdCaptureOutcome,
};
use kangentic_pty_lifecycle::session_row::SessionRow;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentStartupScreen, OpeningPromptDelivery, ProgramStatusFactsWorking, SessionIdCreationOutcome,
    SessionIdHookLoadEvidence, SessionIdHookLoadPhase, SessionIdLoginEvidence,
    SessionIdStoreEvidence, SessionStatus, StartupScreenFacts,
};

use super::facts::{
    PutTag, agent_ended_at, agent_tag, ended_on_its_own, exit_fact_tags,
    is_identified_failure_class, label_of, launch_never_started, runs_here, seconds_bucket,
    shell_label_of, start_path_of, typed_line_tag, typed_line_unseen, yes_no,
};
use super::tags::{hook_node_word, put_trust};
use super::{
    LaunchReporter, LaunchStage, OutputReader, OutputUnreadable, SendOptions, cause_of,
    startup_screen_of,
};
use crate::registry::ManagedSession;
use crate::reports::output_class::LaunchOutputClass;
use crate::reports::settled_host_gap;
use crate::turns::{Answer, begin, settled, soon, within};
use crate::words::words;

/// How long each look for evidence may take.
const STORE_EVIDENCE_WAIT: Duration = Duration::from_secs(2);
const LOGIN_EVIDENCE_WAIT: Duration = Duration::from_secs(25);
const HOOK_LOAD_EVIDENCE_WAIT: Duration = Duration::from_secs(2);
const NODE_EVIDENCE_WAIT: Duration = Duration::from_secs(2);
/// What a late id is measured against can be seen a little after the id.
const LATE_EVIDENCE_SETTLE: Duration = Duration::from_secs(2);
const LATE_EVIDENCE_SETTLE_MS: f64 = 2_000.0;
#[expect(clippy::cast_precision_loss, reason = "half a minute")]
const WINDOW_MS: f64 = SESSION_ID_CAPTURE_WINDOW_MS as f64;
/// An id this soon after a prompt came with it.
const ID_WITH_FIRST_PROMPT_MS: f64 = 1_000.0;
/// An agent that ran for less had no conversation yet.
const AGENT_EXITED_AT_START_MS: f64 = 60_000.0;

/// A look for evidence. One that fails answers that it is unknown.
pub type Check<T> = Rc<dyn Fn() -> LocalBoxFuture<'static, T>>;

/// What can be asked about a session whose id did not come in time.
#[derive(Default)]
pub struct CaptureChecks {
    /// Whether the agent's own files have a conversation of this session.
    pub store: Option<Check<SessionIdStoreEvidence>>,
    pub login: Option<Check<SessionIdLoginEvidence>>,
    /// Whether the agent took up the hooks it was given.
    pub hook_load: Option<
        Rc<dyn Fn(SessionIdHookLoadPhase) -> LocalBoxFuture<'static, SessionIdHookLoadEvidence>>,
    >,
    /// The agent makes its conversation at the first prompt, so before one there is no id to give.
    pub conversation_starts_at_first_prompt: bool,
    pub read_output: Option<OutputReader>,
}

words! {
    /// When the output was read.
    pub enum OutputReadMoment {
        Window = "window",
        AfterLine = "after_line",
        AtOutcome = "at_outcome",
    }
}

/// What the terminal had printed, classified.
#[derive(Debug, Clone)]
struct ClassifiedPrint {
    output_class: LaunchOutputClass,
    read_tags: Tags,
}

#[derive(Debug, Clone)]
struct SessionIdPrint {
    print: ClassifiedPrint,
    output_read: OutputReadMoment,
    prompt_at_read: bool,
    stopped_at_read: bool,
    window_output_class: Option<LaunchOutputClass>,
}

/// The output, or why there is none.
type PrintedOutput = Result<String, LaunchOutputClass>;

/// A session past the window with no id.
struct PendingReport {
    agent: String,
    tags: Tags,
    session: Rc<ManagedSession>,
    store_evidence: Answer<SessionIdStoreEvidence>,
    login_evidence: Answer<SessionIdLoginEvidence>,
    node_evidence: Answer<HookNodeState>,
    hook_load_at_window: Answer<SessionIdHookLoadEvidence>,
    checks: CaptureChecks,
    print_at_window: Answer<SessionIdPrint>,
    line_ran_by_window: bool,
    after_line: RefCell<Option<Answer<SessionIdPrint>>>,
    after_line_timer: Cell<Option<TimerId>>,
    host_gap_mark: Option<GapMark>,
}

/// What this part of the reports keeps.
#[derive(Default)]
pub(super) struct CaptureReports {
    /// The agents of which a late id was reported, and those of which none was.
    late: RefCell<HashSet<String>>,
    never: RefCell<HashSet<String>>,
    late_host_not_scheduled: RefCell<HashSet<String>>,
    behind_user_screen: RefCell<HashSet<String>>,
    with_first_prompt: RefCell<HashSet<String>>,
    window_marks: RefCell<Vec<(Weak<dyn SessionRow>, GapMark)>>,
    pending: RefCell<HashMap<String, Rc<PendingReport>>>,
}

impl CaptureReports {
    /// `noteSessionIdCaptureWindowOpened(session)`
    pub(super) fn note_window_opened(&self, row: &Rc<dyn SessionRow>, mark: GapMark) {
        let mut marks = self.window_marks.borrow_mut();
        marks.retain(|(marked, _)| {
            marked.strong_count() > 0 && !is_same_row(marked, Rc::as_ptr(row))
        });
        marks.push((Rc::downgrade(row), mark));
    }

    fn window_mark_of(&self, session: &Rc<ManagedSession>) -> Option<GapMark> {
        // This computer's terminal host has no part in a session of another one.
        if session.host_id.is_some() {
            return None;
        }
        let marks = self.window_marks.borrow();
        let found = marks
            .iter()
            .find(|(marked, _)| is_same_row(marked, Rc::as_ptr(session)));
        found.map(|(_, mark)| *mark)
    }

    fn latch_of(&self, outcome: &SessionIdCaptureOutcome) -> &RefCell<HashSet<String>> {
        match outcome {
            SessionIdCaptureOutcome::Late { .. } => &self.late,
            SessionIdCaptureOutcome::Never { .. } => &self.never,
        }
    }
}

/// A row is the object, and not its id, which another can have later.
fn is_same_row<T: ?Sized>(marked: &Weak<dyn SessionRow>, row: *const T) -> bool {
    std::ptr::addr_eq(marked.as_ptr(), row)
}

/// What the tags of an outcome are made from, and what they say.
struct Outcome {
    session: Rc<ManagedSession>,
    outcome: SessionIdCaptureOutcome,
    session_status: Option<SessionStatus>,
    id_store: SessionIdStoreEvidence,
    host_gap: SchedulingGap,
    tags: Tags,
}

const fn is_never(outcome: &SessionIdCaptureOutcome) -> bool {
    matches!(outcome, SessionIdCaptureOutcome::Never { .. })
}

const fn is_never_at_ceiling(outcome: &SessionIdCaptureOutcome) -> bool {
    matches!(
        outcome,
        SessionIdCaptureOutcome::Never {
            settled_by: NeverSettledBy::Ceiling,
            ..
        }
    )
}

const fn capture_source_word(source: SessionIdCaptureSource) -> &'static str {
    match source {
        SessionIdCaptureSource::Hook => "hook",
        SessionIdCaptureSource::Status => "status",
        SessionIdCaptureSource::StatusFirst => "status_first",
        SessionIdCaptureSource::Output => "output",
        SessionIdCaptureSource::Scrollback => "scrollback",
        SessionIdCaptureSource::Filesystem => "filesystem",
        SessionIdCaptureSource::Index => "index",
        SessionIdCaptureSource::Unknown => "unknown",
    }
}

const fn folder_scan_word(scan: FolderScanOutcome) -> &'static str {
    match scan {
        FolderScanOutcome::None => "none",
        FolderScanOutcome::Pending => "pending",
        FolderScanOutcome::Found => "found",
        FolderScanOutcome::Empty => "empty",
        FolderScanOutcome::Dropped => "dropped",
        FolderScanOutcome::Failed => "failed",
    }
}

const fn settled_by_word(settled_by: NeverSettledBy) -> &'static str {
    match settled_by {
        NeverSettledBy::Removed => "removed",
        NeverSettledBy::Ceiling => "ceiling",
    }
}

pub(super) fn observed(moment: &Cell<Option<f64>>) -> &'static str {
    yes_no(moment.get().is_some())
}

/// `bucketSince(startedAt, capturedAt)`
fn bucket_since(started_at: Option<f64>, captured_at: f64) -> &'static str {
    started_at.map_or("none", |started_at| {
        seconds_bucket((captured_at - started_at).max(0.0))
    })
}

/// `readsAtOutcome(session, outcome)`: the typed line never ran, so what the window's read saw says nothing.
fn reads_at_outcome(session: &ManagedSession, outcome: &SessionIdCaptureOutcome) -> bool {
    is_never(outcome) && typed_line_unseen(session)
}

/// `mayHaveDiedAtStart(session, outcome, sessionStatus)`
fn may_have_died_at_start(
    session: &ManagedSession,
    outcome: &SessionIdCaptureOutcome,
    session_status: Option<SessionStatus>,
) -> bool {
    is_never_at_ceiling(outcome)
        && session_status == Some(SessionStatus::Exited)
        && ended_on_its_own(session)
        && session.prompt_observed_at.get().is_none()
}

/// `mayHaveNeverRanAtCeiling(session, outcome, sessionStatus)`
fn may_have_never_ran_at_ceiling(
    session: &ManagedSession,
    outcome: &SessionIdCaptureOutcome,
    session_status: Option<SessionStatus>,
) -> bool {
    reads_at_outcome(session, outcome)
        && is_never_at_ceiling(outcome)
        && session_status == Some(SessionStatus::Running)
        && !launch_never_started(session)
        && session.launch_failure_identified_at.get().is_none()
}

fn ran_a_turn(session: &ManagedSession) -> bool {
    session
        .program_status
        .get()
        .is_some_and(|status| status.working == ProgramStatusFactsWorking::Yes)
}

/// `recordsProveNoTurn(session)`
fn records_prove_no_turn(session: &ManagedSession) -> bool {
    match session.program_status.get().map(|status| status.working) {
        Some(ProgramStatusFactsWorking::No) => true,
        Some(ProgramStatusFactsWorking::NoRecords) => session
            .agent
            .as_ref()
            .is_some_and(|agent| agent.records_every_turn(session.agent_cli_version.as_deref())),
        _ => false,
    }
}

/// `capturedOnTime(session, capturedAt)`: it had no prompt at its start, and the id came soon after the first.
fn is_captured_on_time(session: &ManagedSession, captured_at: f64) -> bool {
    session.opening_prompt == Some(OpeningPromptDelivery::None)
        && session
            .prompt_observed_at
            .get()
            .is_some_and(|prompt_at| captured_at - prompt_at <= WINDOW_MS)
}

/// `capturedOnTimeByOutput(session, capturedAt)`: the shell was slow, and the agent was not.
fn is_captured_on_time_by_output(session: &ManagedSession, captured_at: f64) -> bool {
    session.agent_output_at.get().is_some_and(|output_at| {
        (-LATE_EVIDENCE_SETTLE_MS..=WINDOW_MS).contains(&(captured_at - output_at))
    })
}

/// `landedWithFirstPrompt(session, capturedAt)`
fn is_landed_with_first_prompt(session: &ManagedSession, captured_at: f64) -> bool {
    session.prompt_observed_at.get().is_some_and(|prompt_at| {
        (-LATE_EVIDENCE_SETTLE_MS..ID_WITH_FIRST_PROMPT_MS).contains(&(captured_at - prompt_at))
    })
}

/// `explainedBySignedOutCli(session, outcomeKind, login, idStore)`
fn is_explained_by_signed_out_cli(
    session: &ManagedSession,
    outcome: &SessionIdCaptureOutcome,
    login: SessionIdLoginEvidence,
    id_store: SessionIdStoreEvidence,
) -> bool {
    login == SessionIdLoginEvidence::SignedOut
        && session.prompt_observed_at.get().is_none()
        && (!is_never(outcome) || id_store != SessionIdStoreEvidence::Present)
}

/// `explainedByUnusedSession(pending, outcomeKind, idStore)`: nobody gave it anything to do.
fn is_explained_by_unused_session(
    session: &ManagedSession,
    conversation_starts_at_first_prompt: bool,
    outcome: &SessionIdCaptureOutcome,
    id_store: SessionIdStoreEvidence,
) -> bool {
    if !is_never(outcome)
        || session.opening_prompt != Some(OpeningPromptDelivery::None)
        || session.prompt_observed_at.get().is_some()
    {
        return false;
    }
    if id_store == SessionIdStoreEvidence::Absent {
        return true;
    }
    !session.has_user_input.get()
        && conversation_starts_at_first_prompt
        && (session.transient || !session.has_system_submit.get())
}

/// `screenWaitingOnUser(session, print, promptAtRead)`
fn screen_waiting_on_user(
    session: &ManagedSession,
    print: &SessionIdPrint,
) -> Option<AgentStartupScreen> {
    if print.prompt_at_read || print.print.output_class != LaunchOutputClass::StartupScreen {
        return None;
    }
    let screen = startup_screen_of(&print.print.read_tags)?;
    let facts = StartupScreenFacts {
        hook_trust: session.hook_trust,
    };
    let waits = session
        .agent
        .as_ref()?
        .startup_screen_waits_on_user(screen, &facts);
    waits.then_some(screen)
}

/// `agentRanForTag(session, outcome)`
fn agent_ran_for(
    session: &ManagedSession,
    settled_by: NeverSettledBy,
    settled_at: f64,
) -> &'static str {
    let Some(ran_at) = session.agent_ran_at.get() else {
        return "not_run";
    };
    let exited_at = session.exited_at.get();
    let ended_at = match settled_by {
        NeverSettledBy::Removed => Some(exited_at.unwrap_or(settled_at).min(settled_at)),
        NeverSettledBy::Ceiling => exited_at,
    };
    match ended_at {
        Some(ended_at) => seconds_bucket((ended_at - ran_at).max(0.0)),
        None => running_or_unknown(session),
    }
}

/// `agentLifeTag(session)`
fn agent_life(session: &ManagedSession) -> &'static str {
    match (session.agent_ran_at.get(), session.exited_at.get()) {
        (None, _) => "not_run",
        (Some(_), None) => running_or_unknown(session),
        (Some(ran_at), Some(exited_at)) => {
            seconds_bucket((agent_ended_at(session, ran_at, exited_at) - ran_at).max(0.0))
        }
    }
}

fn running_or_unknown(session: &ManagedSession) -> &'static str {
    if session.status.get() == SessionStatus::Running {
        "running"
    } else {
        "unknown"
    }
}

impl Outcome {
    fn is_tag(&self, name: &str, value: &str) -> bool {
        self.tags.get(name).is_some_and(|tag| tag == value)
    }

    /// `neverHadConversation(session, captureTags)`
    fn never_had_conversation(&self) -> bool {
        records_prove_no_turn(&self.session)
            && !self.is_tag("opening_prompt", "none")
            && self.is_tag("id_store", "absent")
            && self.is_tag("fs_scan", "empty")
            && self.is_tag("prompt_seen", "no")
    }

    fn may_have_no_conversation(&self) -> bool {
        self.id_store != SessionIdStoreEvidence::Present && !ran_a_turn(&self.session)
    }

    /// `exitedWithNoConversation(session, outcome, sessionStatus, idStore)`
    fn exited_with_no_conversation(&self) -> bool {
        let session = &*self.session;
        let ran_shortly = || {
            let (Some(ran_at), Some(exited_at)) =
                (session.agent_ran_at.get(), session.exited_at.get())
            else {
                return false;
            };
            agent_ended_at(session, ran_at, exited_at) - ran_at < AGENT_EXITED_AT_START_MS
        };
        self.may_have_no_conversation()
            && may_have_died_at_start(session, &self.outcome, self.session_status)
            && ran_shortly()
    }

    /// `exitedAtPrintWithNoConversation(...)`: the shell was back at its prompt when the output was read.
    fn exited_at_print_with_no_conversation(&self, print: &SessionIdPrint) -> bool {
        let is_untouched = self.is_tag("prompt_seen", "no")
            && self.is_tag("user_input", "no")
            && self.is_tag("system_submit", "no");
        is_never(&self.outcome)
            && (self.never_had_conversation() || is_untouched && self.may_have_no_conversation())
            && !print.stopped_at_read
            && print.print.output_class == LaunchOutputClass::Other
            && print
                .print
                .read_tags
                .get("other_from")
                .is_some_and(|from| from == "agent_exited")
    }

    /// `neverRanAtCeiling(...)`: the shell never ran the line, so there was no agent to give an id. A shell that stopped
    /// at a question in its startup files says so with its newest line, whatever it erased around that.
    fn never_ran_at_ceiling(&self, print: &SessionIdPrint) -> bool {
        let is_tag = |name: &str, value: &str| {
            let tag = print.print.read_tags.get(name);
            tag.is_some_and(|tag| tag == value)
        };
        may_have_never_ran_at_ceiling(&self.session, &self.outcome, self.session_status)
            && !print.stopped_at_read
            && self.id_store != SessionIdStoreEvidence::Present
            && print.print.output_class == LaunchOutputClass::Other
            && (is_tag("clear_shape", "none")
                || is_tag("other_unknown_by", "no_handoff") && is_tag("newest_line", "question"))
    }

    /// `hookFindingTags(captureTags, outcomeKind)`: the hooks were trusted, and none ever spoke.
    fn has_silent_hooks(&self) -> bool {
        let had_conversation = !is_never(&self.outcome) || self.is_tag("id_store", "present");
        had_conversation
            && self.is_tag("hook_trust", "confirmed")
            && self.is_tag("hook_seen", "no")
            && !self.is_tag("hook_load", "events")
    }

    /// The outcome's tags with what the output said, as a report sends them.
    fn tags_with_print(&self, print: &ClassifiedPrint, output_read: OutputReadMoment) -> Tags {
        let mut tags = self.tags.clone();
        if self.has_silent_hooks() {
            tags.put("hook_finding", "trusted_never_spoke");
        }
        tags.put("output_class", print.output_class.as_str());
        tags.put("output_read", output_read.as_str());
        tags.extend(print.read_tags.clone());
        tags
    }
}

fn put_window_output_class(tags: &mut Tags, print: &SessionIdPrint) {
    if let Some(output_class) = print.window_output_class {
        tags.put("window_output_class", output_class.as_str());
    }
}

/// How a log line says that an id was late or missing.
const fn gave_no_id(outcome: &SessionIdCaptureOutcome) -> &'static str {
    if is_never(outcome) {
        "gave no session ID"
    } else {
        "gave its session ID late"
    }
}

impl LaunchReporter {
    /// `boundedEvidence(check, answers, waitMs)`
    fn bounded_evidence<T: Copy + 'static>(
        &self,
        check: Option<Check<T>>,
        unknown: T,
        wait: Duration,
    ) -> Answer<T> {
        let Some(check) = check else {
            return settled(unknown);
        };
        let main = self.parts.main.clone();
        soon(&self.parts.main, async move {
            within(&main, wait, check()).await.unwrap_or(unknown)
        })
    }

    fn store_evidence(&self, checks: &CaptureChecks) -> Answer<SessionIdStoreEvidence> {
        self.bounded_evidence(
            checks.store.clone(),
            SessionIdStoreEvidence::Unknown,
            STORE_EVIDENCE_WAIT,
        )
    }

    fn hook_load_evidence(
        &self,
        checks: &CaptureChecks,
        phase: SessionIdHookLoadPhase,
    ) -> Answer<SessionIdHookLoadEvidence> {
        let check = checks.hook_load.clone().map(|check| {
            let of_phase: Check<SessionIdHookLoadEvidence> = Rc::new(move || check(phase));
            of_phase
        });
        self.bounded_evidence(
            check,
            SessionIdHookLoadEvidence::Unknown,
            HOOK_LOAD_EVIDENCE_WAIT,
        )
    }

    /// `nodeOnPathEvidence(session)`: whether a hook finds a `node` to run.
    fn node_evidence(&self, session: &ManagedSession) -> Answer<HookNodeState> {
        if !runs_here(session) {
            return settled(HookNodeState::Unknown);
        }
        if let Some(stamped) = session.node_on_path_at_spawn
            && stamped != HookNodeState::Unknown
        {
            return settled(stamped);
        }
        let main = self.parts.main.clone();
        let lookup = (self.parts.find_program)("node".to_owned());
        begin(&self.parts.main, async move {
            match within(&main, NODE_EVIDENCE_WAIT, lookup).await {
                None => HookNodeState::Unknown,
                Some(found) if found.is_empty() => HookNodeState::No,
                Some(_) => HookNodeState::Yes,
            }
        })
    }

    /// `readPrintedOutput(readOutput)`
    fn read_printed_output(&self, read_output: Option<&OutputReader>) -> Answer<PrintedOutput> {
        let Some(read_output) = read_output else {
            return settled(Err(LaunchOutputClass::NotRead));
        };
        let reading = read_output();
        soon(&self.parts.main, async move {
            match reading.await {
                Ok(text) if text.is_empty() => Err(LaunchOutputClass::NotRead),
                Ok(text) => Ok(text),
                Err(OutputUnreadable(_)) => Err(LaunchOutputClass::Unreadable),
            }
        })
    }

    /// `classifiedPrintOf(session, output)`
    fn classified_print_of(
        &self,
        session: &ManagedSession,
        output: PrintedOutput,
    ) -> ClassifiedPrint {
        let (output_class, read_tags) = match output {
            Ok(text) => self.classified_output_of(session, &text),
            Err(unread) => (unread, Tags::new()),
        };
        ClassifiedPrint {
            output_class,
            read_tags,
        }
    }

    /// `readSessionIdPrint(session, readOutput, outputRead)`
    fn read_session_id_print(
        self: &Rc<Self>,
        session: &Rc<ManagedSession>,
        read_output: Option<&OutputReader>,
        output_read: OutputReadMoment,
    ) -> Answer<SessionIdPrint> {
        let prompt_at_read = session.prompt_observed_at.get().is_some();
        let stopped_at_read = !ended_on_its_own(session);
        let output = self.read_printed_output(read_output);
        let (this, session) = (self.clone(), session.clone());
        soon(&self.parts.main, async move {
            SessionIdPrint {
                print: this.classified_print_of(&session, output.await),
                output_read,
                prompt_at_read,
                stopped_at_read,
                window_output_class: None,
            }
        })
    }

    /// `noteSessionIdCaptureWindowPassed(session, ...)`: keeps what is known now, for the outcome.
    pub fn note_session_id_capture_window_passed(
        self: &Rc<Self>,
        session: &Rc<ManagedSession>,
        checks: CaptureChecks,
    ) {
        let capture = &self.capture;
        let agent = agent_tag(session.agent_name.as_deref());
        if capture.never.borrow().contains(agent) && capture.late.borrow().contains(agent) {
            return;
        }
        let replaced = capture.pending.borrow().get(&session.id).cloned();
        if let Some(replaced) = replaced {
            self.cancel_after_line_read(&replaced);
        }
        let mut tags = Tags::new();
        tags.put(
            "agent_cli_version",
            cli_version_tag(session.agent_cli_version.as_deref()),
        );
        tags.put("start_path", start_path_of(session));
        tags.put("shell", shell_label_of(&session.shell));
        let opening_prompt = session
            .opening_prompt
            .map_or("unknown", OpeningPromptDelivery::as_str);
        tags.put("opening_prompt", opening_prompt);
        let creation = session
            .session_id_creation
            .map_or("unknown", SessionIdCreationOutcome::as_str);
        tags.put("create_chat", creation);
        tags.put("hook_seen", observed(&session.agent_hook_line_at));
        tags.put("agent_started", observed(&session.agent_start_observed_at));
        tags.put("first_output", observed(&session.first_output_at));
        put_trust(&mut tags, session);
        if let Some(major) = session.plugin_major {
            tags.put("plugin_major", major.as_str());
        }

        let read_output = checks.read_output.as_ref();
        let pending = PendingReport {
            print_at_window: self.read_session_id_print(
                session,
                read_output,
                OutputReadMoment::Window,
            ),
            line_ran_by_window: session.agent_output_at.get().is_some(),
            after_line: RefCell::default(),
            after_line_timer: Cell::default(),
            host_gap_mark: capture.window_mark_of(session),
            agent: agent.to_owned(),
            tags,
            store_evidence: self.store_evidence(&checks),
            login_evidence: self.bounded_evidence(
                checks.login.clone(),
                SessionIdLoginEvidence::Unknown,
                LOGIN_EVIDENCE_WAIT,
            ),
            node_evidence: self.node_evidence(session),
            hook_load_at_window: self.hook_load_evidence(&checks, SessionIdHookLoadPhase::Window),
            session: session.clone(),
            checks,
        };
        let id = session.id.clone();
        capture.pending.borrow_mut().insert(id, Rc::new(pending));
    }

    /// `armAfterLineRead(session, lineRanAt)`: a shell that was slow gets its agent the whole window again, and
    /// the output is read at its end.
    pub(super) fn arm_after_line_read(
        self: &Rc<Self>,
        session: &Rc<ManagedSession>,
        line_ran_at: f64,
    ) {
        let pending = self.capture.pending.borrow().get(&session.id).cloned();
        let Some(pending) = pending else { return };
        if pending.line_ran_by_window
            || pending.after_line.borrow().is_some()
            || pending.after_line_timer.get().is_some()
        {
            return;
        }
        let wait_ms = (line_ran_at + WINDOW_MS - self.now_ms()).max(0.0);
        let (this, session) = (Rc::downgrade(self), session.clone());
        let of_timer = pending.clone();
        let timer =
            self.parts
                .main
                .timers
                .after(Duration::from_secs_f64(wait_ms / 1000.0), move || {
                    let pending = of_timer;
                    pending.after_line_timer.set(None);
                    let Some(this) = this.upgrade() else { return };
                    let current = this.capture.pending.borrow().get(&session.id).cloned();
                    if !current.is_some_and(|current| Rc::ptr_eq(&current, &pending))
                        || this.is_shutting_down()
                    {
                        return;
                    }
                    let read_output = pending.checks.read_output.as_ref();
                    let print = this.read_session_id_print(
                        &session,
                        read_output,
                        OutputReadMoment::AfterLine,
                    );
                    pending.after_line.replace(Some(print));
                });
        pending.after_line_timer.set(Some(timer));
    }

    fn cancel_after_line_read(&self, pending: &PendingReport) {
        if let Some(timer) = pending.after_line_timer.take() {
            self.parts.main.timers.clear(timer);
        }
    }

    /// `settledSessionIdPrint(pending, waitingForLineRead, readAtOutcome)`: the latest output that says
    /// something.
    fn settled_session_id_print(
        self: &Rc<Self>,
        pending: &PendingReport,
        is_waiting_for_line_read: bool,
        reads_at_outcome: bool,
    ) -> Answer<SessionIdPrint> {
        let at_window = pending.print_at_window.clone();
        let after_line = pending.after_line.borrow().clone();
        let reads_now = after_line.is_none() && (is_waiting_for_line_read || reads_at_outcome);
        let later = after_line.or_else(|| {
            let read_output = pending.checks.read_output.as_ref();
            reads_now.then(|| {
                self.read_session_id_print(
                    &pending.session,
                    read_output,
                    OutputReadMoment::AtOutcome,
                )
            })
        });
        let Some(later) = later else {
            return at_window;
        };
        soon(&self.parts.main, async move {
            let print = later.await;
            let is_read = !matches!(
                print.print.output_class,
                LaunchOutputClass::NotRead | LaunchOutputClass::Unreadable
            );
            if !is_read {
                return at_window.await;
            }
            if !(reads_now && reads_at_outcome) {
                return print;
            }
            SessionIdPrint {
                window_output_class: Some(at_window.await.print.output_class),
                ..print
            }
        })
    }

    /// `lateEvidenceSettled(session, capturedBy, capturedAt)`
    fn late_evidence_settled(
        &self,
        session: &ManagedSession,
        outcome: &SessionIdCaptureOutcome,
    ) -> Answer<()> {
        let SessionIdCaptureOutcome::Late {
            captured_by,
            captured_at,
            ..
        } = *outcome
        else {
            return settled(());
        };
        let is_prompt_pending = session.opening_prompt.is_some()
            && session.prompt_observed_at.get().is_none()
            && !(session.opening_prompt != Some(OpeningPromptDelivery::None)
                && is_captured_on_time_by_output(session, captured_at));
        let is_output_pending = captured_by == SessionIdCaptureSource::Output
            && session.agent_output_at.get().is_none();
        if !is_prompt_pending && !is_output_pending {
            return settled(());
        }
        let main = self.parts.main.clone();
        begin(&self.parts.main, async move {
            main.sleep(LATE_EVIDENCE_SETTLE).await
        })
    }

    /// `settleTimeStoreEvidence(pending)`: what the agent's files say now, or else what they said.
    fn settle_time_store_evidence(
        &self,
        pending: &PendingReport,
    ) -> Answer<SessionIdStoreEvidence> {
        let at_window = pending.store_evidence.clone();
        if pending.checks.store.is_none() {
            return at_window;
        }
        let now = self.store_evidence(&pending.checks);
        soon(&self.parts.main, async move {
            let at_window = at_window.await;
            match now.await {
                SessionIdStoreEvidence::Unknown if at_window == SessionIdStoreEvidence::Present => {
                    at_window
                }
                now => now,
            }
        })
    }

    /// `reportSessionIdCaptureOutcome(sessionId, outcome, sessionStatus, readOutputOf)`
    pub fn report_session_id_capture_outcome(
        self: &Rc<Self>,
        session_id: &str,
        outcome: SessionIdCaptureOutcome,
        session_status: Option<SessionStatus>,
        read_output_of: impl FnOnce(&Rc<ManagedSession>) -> Option<OutputReader>,
    ) {
        let pending = self.capture.pending.borrow_mut().remove(session_id);
        let Some(pending) = pending else { return };
        let is_waiting_for_line_read = pending.after_line_timer.get().is_some();
        self.cancel_after_line_read(&pending);
        if self.is_shutting_down() {
            return;
        }
        let session = pending.session.clone();
        let may_be_death_at_start = may_have_died_at_start(&session, &outcome, session_status);
        let may_have_never_ran = may_have_never_ran_at_ceiling(&session, &outcome, session_status);
        let is_reported = self
            .capture
            .latch_of(&outcome)
            .borrow()
            .contains(&pending.agent);
        if is_reported && !may_be_death_at_start && !may_have_never_ran {
            return;
        }
        // One of the two: what was printed by the end, or what the reads on the way found.
        let printed = may_be_death_at_start
            .then(|| self.read_printed_output(read_output_of(&session).as_ref()));
        let settled_print = (!may_be_death_at_start).then(|| {
            let reads_at_outcome = reads_at_outcome(&session, &outcome);
            self.settled_session_id_print(&pending, is_waiting_for_line_read, reads_at_outcome)
        });
        let host_gap = settled_host_gap(
            &self.parts.main,
            &self.parts.host_gap,
            pending.host_gap_mark,
        );
        let late_evidence = self.late_evidence_settled(&session, &outcome);
        let id_store = if is_never(&outcome) {
            self.settle_time_store_evidence(&pending)
        } else {
            pending.store_evidence.clone()
        };
        let hook_load = self.hook_load_evidence(&pending.checks, SessionIdHookLoadPhase::Outcome);

        let this = self.clone();
        self.parts.main.spawn(async move {
            let id_store = id_store.await;
            let login = pending.login_evidence.clone().await;
            let node_on_path = pending.node_evidence.clone().await;
            let hook_load = match hook_load.await {
                SessionIdHookLoadEvidence::Unknown => pending.hook_load_at_window.clone().await,
                now => {
                    pending.hook_load_at_window.clone().await;
                    now
                }
            };
            let host_gap = host_gap.await;
            late_evidence.await;
            if this.is_shutting_down() || this.is_excused(&pending, &outcome, login, id_store) {
                return;
            }
            let mut tags = capture_tags_of(&pending, &outcome, session_status);
            tags.put("id_store", id_store.as_str());
            tags.put("login", login.as_str());
            tags.put("node_on_path", hook_node_word(node_on_path));
            tags.put("hook_load", hook_load.as_str());
            let known = Outcome {
                session,
                outcome,
                session_status,
                id_store,
                host_gap,
                tags,
            };
            match (printed, settled_print) {
                (Some(printed), _) => this.report_death_at_start(&pending, &known, printed).await,
                (None, Some(print)) => this.report_with_print(&pending, &known, &print.await),
                (None, None) => {}
            }
        });
    }

    /// Whether the id was on time after all, or the agent had nobody signed in. Says so in the log.
    fn is_excused(
        &self,
        pending: &PendingReport,
        outcome: &SessionIdCaptureOutcome,
        login: SessionIdLoginEvidence,
        id_store: SessionIdStoreEvidence,
    ) -> bool {
        let session = &*pending.session;
        let (agent, label) = (&pending.agent, label_of(&session.id));
        if let SessionIdCaptureOutcome::Late {
            captured_at,
            captured_after_ms,
            ..
        } = *outcome
        {
            if is_captured_on_time(session, captured_at) {
                return true;
            }
            if is_captured_on_time_by_output(session, captured_at) {
                let seconds = js::round(captured_after_ms / 1000.0);
                tracing::warn!(
                    "[session-manager] {agent} gave its session ID with its first output for session {label}, \
                     {seconds}s after spawn: on time by that output, so nothing is reported."
                );
                return true;
            }
        }
        if is_explained_by_signed_out_cli(session, outcome, login, id_store) {
            tracing::warn!(
                "[session-manager] {agent} {} for session {label}: its CLI held no login at launch, so nothing \
                 is reported.",
                gave_no_id(outcome),
            );
            return true;
        }
        false
    }

    /// The terminal ended with no prompt seen: the agent died at its start, or its id is missing.
    async fn report_death_at_start(
        self: &Rc<Self>,
        pending: &PendingReport,
        known: &Outcome,
        printed: Answer<PrintedOutput>,
    ) {
        if known.exited_with_no_conversation() {
            let tags = known.tags.clone();
            let Some(tags) = self.claim_no_conversation(&known.session, tags) else {
                return;
            };
            let print = self.classified_print_of(&known.session, printed.await);
            self.send_no_conversation(&known.session, tags, print);
            return;
        }
        let print = self.classified_print_of(&known.session, printed.await);
        if self.is_shutting_down() {
            return;
        }
        let is_named_failure =
            known.may_have_no_conversation() && is_identified_failure_class(print.output_class);
        if is_named_failure || known.never_had_conversation() {
            if let Some(tags) = self.claim_no_conversation(&known.session, known.tags.clone()) {
                self.send_no_conversation(&known.session, tags, print);
            }
            return;
        }
        let mut tags = known.tags_with_print(&print, OutputReadMoment::AtOutcome);
        tags.extend(exit_fact_tags(&known.session));
        self.send_capture_report(pending, known, tags);
    }

    fn report_with_print(
        self: &Rc<Self>,
        pending: &PendingReport,
        known: &Outcome,
        print: &SessionIdPrint,
    ) {
        if self.is_shutting_down() {
            return;
        }
        let session = &known.session;
        if known.exited_at_print_with_no_conversation(print) {
            let mut tags = known.tags.clone();
            tags.put("output_read", print.output_read.as_str());
            if let Some(tags) = self.claim_no_conversation(session, tags) {
                self.send_no_conversation(session, tags, print.print.clone());
            }
            return;
        }
        if known.never_ran_at_ceiling(print) {
            self.report_never_started_at_ceiling(known, print);
            return;
        }
        // Somebody typed past the screen, so it is not what held the id back.
        let is_typed_past = is_never(&known.outcome)
            && (known.is_tag("user_input", "yes") || known.is_tag("system_submit", "yes"));
        if !is_typed_past && let Some(screen) = screen_waiting_on_user(session, print) {
            self.count_id_behind_user_screen(&pending.agent, known, screen);
            return;
        }
        let is_held_by_own_screen =
            print.print.output_class == LaunchOutputClass::StartupScreen && !print.prompt_at_read;
        if let SessionIdCaptureOutcome::Late { captured_at, .. } = known.outcome
            && is_landed_with_first_prompt(session, captured_at)
            && !is_held_by_own_screen
        {
            self.count_id_with_first_prompt(&pending.agent, known);
            return;
        }
        let mut tags = known.tags_with_print(&print.print, print.output_read);
        put_window_output_class(&mut tags, print);
        self.send_capture_report(pending, known, tags);
    }

    /// `sendCaptureReport(captureTags, idStore, hostGap)`
    fn send_capture_report(&self, pending: &PendingReport, known: &Outcome, mut tags: Tags) {
        let agent = &pending.agent;
        let session = &*known.session;
        let label = label_of(&session.id);
        if is_never(&known.outcome)
            && session.launch_failure_noted.get()
            && known.id_store != SessionIdStoreEvidence::Present
        {
            warn_already_reported(session, agent);
            return;
        }
        let starts_at_first_prompt = pending.checks.conversation_starts_at_first_prompt;
        if is_explained_by_unused_session(
            session,
            starts_at_first_prompt,
            &known.outcome,
            known.id_store,
        ) {
            tracing::warn!(
                "[session-manager] {agent} gave no session ID for session {label}: no prompt reached it and \
                 nobody used it, so nothing is reported."
            );
            return;
        }
        if !is_never(&known.outcome) && known.host_gap == SchedulingGap::Yes {
            self.count_late_id_host_not_scheduled(agent, label);
            return;
        }
        if !self
            .capture
            .latch_of(&known.outcome)
            .borrow_mut()
            .insert(agent.clone())
        {
            return;
        }
        let (name, message, group, level) = match known.outcome {
            SessionIdCaptureOutcome::Late { .. } => (
                "AgentSessionIdCapturedLateError",
                "Agent session id captured late",
                "agent-session-id-captured-late",
                ReportLevel::Warning,
            ),
            SessionIdCaptureOutcome::Never { .. } => (
                "AgentSessionIdNotCapturedError",
                "Agent session id not captured",
                "agent-session-id-not-captured",
                ReportLevel::Error,
            ),
        };
        tags.put("host_gap", known.host_gap.as_str());
        let mut event = Tags::new();
        event.put("source", "agent_session_id");
        event.extend(tags);
        let details = ReportDetails {
            tags: event,
            fingerprint: Some(vec![group.to_owned(), agent.clone()]),
            level,
            ..ReportDetails::default()
        };
        let error = Caught::named(name, &format!("{message} ({agent})"));
        self.parts.errors.report_handled_error(&error, details);
    }

    /// The first half of `reportExitedWithNoConversation`: the tags of the report, or `None` when this start
    /// was reported before.
    fn claim_no_conversation(&self, session: &ManagedSession, capture_tags: Tags) -> Option<Tags> {
        if session.launch_failure_noted.replace(true) {
            warn_already_reported(session, agent_tag(session.agent_name.as_deref()));
            return None;
        }
        let mut tags = self.launch_tags_of(session);
        tags.extend(capture_tags);
        tags.extend(exit_fact_tags(session));
        Some(tags)
    }

    fn send_no_conversation(
        &self,
        session: &ManagedSession,
        mut tags: Tags,
        print: ClassifiedPrint,
    ) {
        if self.is_shutting_down() {
            return;
        }
        tags.extend(print.read_tags);
        self.send_classified(
            session,
            LaunchStage::AgentExited,
            "no_conversation",
            tags,
            print.output_class,
            SendOptions::default(),
        );
    }

    /// `reportNeverStartedAtCeiling(session, captureTags, print, hostGap)`
    fn report_never_started_at_ceiling(&self, known: &Outcome, print: &SessionIdPrint) {
        let session = &*known.session;
        if session.launch_failure_noted.replace(true) {
            tracing::warn!(
                "[AGENT-LAUNCH] session={} stage=never_started judge=id_ceiling agent={} already_reported=yes",
                label_of(&session.id),
                agent_tag(session.agent_name.as_deref()),
            );
            return;
        }
        let output_class = print.print.output_class;
        let mut tags = self.launch_tags_of(session);
        tags.extend(known.tags.clone());
        tags.extend(print.print.read_tags.clone());
        put_window_output_class(&mut tags, print);
        tags.put("output_read", print.output_read.as_str());
        tags.put("host_gap", known.host_gap.as_str());
        tags.put("judge", "id_ceiling");
        let cause = cause_of(output_class);
        self.send_classified(
            session,
            LaunchStage::NeverStarted,
            cause,
            tags,
            output_class,
            SendOptions::default(),
        );
    }

    /// `countLateIdHostNotScheduled(agent, sessionId)`
    fn count_late_id_host_not_scheduled(&self, agent: &str, label: &str) {
        tracing::warn!(
            "[session-manager] {agent} gave its session ID late for session {label}: the OS did not run the pty \
             host in its window, so nothing is reported."
        );
        if !self
            .capture
            .late_host_not_scheduled
            .borrow_mut()
            .insert(agent.to_owned())
        {
            return;
        }
        self.count(
            "app_error",
            &[
                ("source", "agent_session_id"),
                (
                    "message",
                    "An agent session id came late while the OS did not run the pty host",
                ),
                ("reason", "late_id_host_not_scheduled"),
                ("agent", agent),
                ("platform", self.parts.platform.as_str()),
            ],
        );
    }

    /// `countIdBehindUserScreen(agent, sessionId, screen, outcomeKind)`
    fn count_id_behind_user_screen(
        &self,
        agent: &str,
        known: &Outcome,
        screen: AgentStartupScreen,
    ) {
        tracing::warn!(
            "[session-manager] {agent} {} for session {}: it waited on a {screen} screen before its first turn, \
             so nothing is reported.",
            gave_no_id(&known.outcome),
            label_of(&known.session.id),
        );
        if !self
            .capture
            .behind_user_screen
            .borrow_mut()
            .insert(format!("{agent}:{screen}"))
        {
            return;
        }
        self.count(
            "app_error",
            &[
                ("source", "agent_session_id"),
                (
                    "message",
                    "An agent session id waited behind a startup screen its user answers",
                ),
                ("reason", "id_behind_user_screen"),
                ("agent", agent),
                ("startup_screen", screen.as_str()),
                ("platform", self.parts.platform.as_str()),
            ],
        );
    }

    /// `countIdWithFirstPrompt(agent, sessionId, captureTags)`
    fn count_id_with_first_prompt(&self, agent: &str, known: &Outcome) {
        tracing::warn!(
            "[session-manager] {agent} gave its session ID late for session {}, with its first prompt: its \
             start was slow, so nothing is reported.",
            label_of(&known.session.id),
        );
        if !self
            .capture
            .with_first_prompt
            .borrow_mut()
            .insert(agent.to_owned())
        {
            return;
        }
        let tag = |name: &str| known.tags.get(name).map_or("", String::as_str);
        self.count(
            "app_error",
            &[
                ("source", "agent_session_id"),
                (
                    "message",
                    "An agent session id came late, with the first prompt of its session",
                ),
                ("reason", "id_with_first_prompt"),
                ("agent", agent),
                ("opening_prompt", tag("opening_prompt")),
                ("typed_line_s", tag("typed_line_s")),
                ("captured_after_s", tag("captured_after_s")),
                ("platform", self.parts.platform.as_str()),
            ],
        );
    }
}

fn warn_already_reported(session: &ManagedSession, agent: &str) {
    tracing::warn!(
        "[AGENT-LAUNCH] session={} stage=agent_exited cause=no_conversation agent={agent} already_reported=yes",
        label_of(&session.id),
    );
}

/// What the row says at the outcome, over what it said at the window.
fn capture_tags_of(
    pending: &PendingReport,
    outcome: &SessionIdCaptureOutcome,
    session_status: Option<SessionStatus>,
) -> Tags {
    let session = &*pending.session;
    let mut tags = Tags::new();
    tags.put("agent", &pending.agent);
    tags.extend(pending.tags.clone());
    tags.put("prompt_seen", observed(&session.prompt_observed_at));
    tags.put("hook_seen", observed(&session.agent_hook_line_at));
    tags.put("user_input", yes_no(session.has_user_input.get()));
    tags.put("system_submit", yes_no(session.has_system_submit.get()));
    let ran_by = match (session.agent_ran_by.get(), session.agent_ran_at.get()) {
        (Some(ran_by), _) => ran_by.as_str(),
        (None, Some(_)) => "unknown",
        (None, None) => "not_run",
    };
    tags.put("agent_ran_by", ran_by);
    tags.put("typed_line_s", typed_line_tag(session));
    let filesystem_scan = match *outcome {
        SessionIdCaptureOutcome::Late {
            captured_after_ms,
            captured_at,
            captured_by,
            filesystem_scan,
        } => {
            tags.put("captured_after_s", seconds_bucket(captured_after_ms));
            tags.put(
                "after_prompt_s",
                bucket_since(session.prompt_observed_at.get(), captured_at),
            );
            tags.put(
                "after_output_s",
                bucket_since(session.agent_output_at.get(), captured_at),
            );
            tags.put("captured_by", capture_source_word(captured_by));
            filesystem_scan
        }
        SessionIdCaptureOutcome::Never {
            settled_by,
            settled_at,
            filesystem_scan,
        } => {
            tags.put("settled_by", settled_by_word(settled_by));
            tags.put(
                "session_status",
                session_status.map_or("removed", SessionStatus::as_str),
            );
            tags.put(
                "agent_ran_for_s",
                agent_ran_for(session, settled_by, settled_at),
            );
            tags.put("agent_life_s", agent_life(session));
            let status = session.program_status.get();
            tags.put(
                "status_working",
                status.map_or("unknown", |status| status.working.as_str()),
            );
            tags.put(
                "screen_before_exit",
                status.map_or("unknown", |status| status.last_screen.as_str()),
            );
            filesystem_scan
        }
    };
    tags.put("fs_scan", folder_scan_word(filesystem_scan));
    tags
}
