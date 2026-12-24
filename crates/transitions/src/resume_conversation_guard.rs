//! Whether the conversation a resume would open still exists, read from the task's records, from what their
//! hooks left on the disk, and from the agent itself. A conversation is given up only on proof.

use kangentic_agent_common::agent::cli_target::{
    CliPlace, SshCliPlace, host_path_for_target, is_same_cli_place, place_of_record,
};
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_agent_launch::disk::{FileState, file_state_of, is_confirmed_missing, names_a_file_here};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ConversationGoneRefusal, Number, OrUnknown, ResumeEvidenceSummary, ResumeEvidenceSummaryAgentReport,
    ResumeEvidenceSummaryCwd, ResumeEvidenceSummaryTranscript, ResumeEvidenceSummaryTurns,
    ResumeTranscriptFacts, ResumedSessionEnd, SessionRecord, SessionRecordStatus, SuspendedBy,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{Agent, ConversationProof, GoneConversation};
use crate::session_disk::SessionDisk;
use crate::short;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResumeConversationVerdict {
    /// The agent never wrote the conversation.
    NeverStarted,
    /// It had turns, and it is gone.
    Expired,
    /// Nothing is proven, so it is resumed.
    Unknown,
}

/// One session of a conversation.
#[derive(Debug, Clone, PartialEq)]
pub enum LineageRecord {
    Row(Box<SessionRecord>),
    /// Its row is gone, and the files of its session may still be there.
    FolderOnly(String),
}

impl LineageRecord {
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Row(record) => &record.id,
            Self::FolderOnly(id) => id,
        }
    }

    #[must_use]
    pub fn row(&self) -> Option<&SessionRecord> {
        match self {
            Self::Row(record) => Some(record),
            Self::FolderOnly(_) => None,
        }
    }

    /// Where its agent's CLI ran.
    fn place(&self) -> Option<CliPlace> {
        place_of_record(self.row()?.cli_target.as_deref())
    }
}

/// The sessions of one conversation: the one a resume takes over from, then the others.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResumeLineage {
    pub lineage: Vec<LineageRecord>,
    pub last_active_at: Option<String>,
}

/// `task_records` are the task's, the latest first.
#[must_use]
pub fn resolve_resume_lineage(
    task_records: &[SessionRecord],
    retiring_record_id: Option<&str>,
    resumed_agent_session_id: &str,
) -> ResumeLineage {
    let is_retiring = |record: &&SessionRecord| Some(record.id.as_str()) == retiring_record_id;
    let row = |record: &SessionRecord| LineageRecord::Row(Box::new(record.clone()));
    let retiring = task_records.iter().find(is_retiring);
    let first = match (retiring, retiring_record_id) {
        (Some(record), _) => Some(row(record)),
        (None, Some(id)) if !id.is_empty() => Some(LineageRecord::FolderOnly(id.to_owned())),
        (None, _) => None,
    };
    let others = task_records.iter().filter(|record| {
        !is_retiring(record) && record.agent_session_id.as_deref() == Some(resumed_agent_session_id)
    });
    let last_active_at = retiring.map(|record| {
        let ended = record.suspended_at.as_ref().or(record.exited_at.as_ref());
        ended.unwrap_or(&record.started_at).clone()
    });
    ResumeLineage {
        lineage: first.into_iter().chain(others.map(row)).collect(),
        last_active_at,
    }
}

/// A resume whose conversation is looked for.
#[derive(Clone, Copy)]
pub struct ResumeConversation<'a> {
    pub agent: &'a dyn Agent,
    pub disk: &'a SessionDisk,
    pub agent_session_id: &'a str,
    pub records: &'a [LineageRecord],
    /// Where the agent will run.
    pub cwd: &'a str,
    pub project_path: Option<&'a str>,
    /// Where the CLI will run. `None` when the caller cannot say, and `Some(None)` on this computer.
    pub place: Option<Option<&'a CliPlace>>,
    /// Where the conversation ran before.
    pub resume_from_cwd: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeConversationAssessment {
    pub verdict: ResumeConversationVerdict,
    pub evidence: Option<ResumeEvidenceSummary>,
    /// The new conversation is asked what the lost one was ([`owed_prompt_of`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub prompt_owed: bool,
}

/// [`assess_resume_conversation_with_evidence`], without the evidence.
pub async fn assess_resume_conversation(resume: ResumeConversation<'_>) -> ResumeConversationVerdict {
    assess_resume_conversation_with_evidence(resume).await.verdict
}

pub async fn assess_resume_conversation_with_evidence(
    resume: ResumeConversation<'_>,
) -> ResumeConversationAssessment {
    use ResumeConversationVerdict::{Expired, NeverStarted, Unknown};

    let ResumeConversation {
        agent,
        disk,
        agent_session_id,
        records,
        cwd,
        place: spawn_place,
        ..
    } = resume;
    let assessed = |verdict, evidence, prompt_owed| ResumeConversationAssessment {
        verdict,
        evidence,
        prompt_owed,
    };
    let Some(project_path) = given(resume.project_path) else {
        return assessed(Unknown, None, false);
    };
    let lineage = Lineage {
        agent,
        disk,
        agent_session_id,
        records,
        project_path,
    };
    let known = lineage.evidence().await;
    let checked_transcript = known
        .first_report
        .as_ref()
        .map(|report| &report.transcript_path)
        .filter(|path| !path.is_empty())
        .or(known.reported_paths.first());
    let mut evidence = ResumeEvidenceSummary {
        turns: if known.had_turns {
            ResumeEvidenceSummaryTurns::Yes
        } else {
            ResumeEvidenceSummaryTurns::No
        },
        agent_report: known
            .first_report
            .as_ref()
            .map_or(ResumeEvidenceSummaryAgentReport::None, |report| report.source),
        transcript: match checked_transcript {
            Some(_) => ResumeEvidenceSummaryTranscript::Unknown,
            None => ResumeEvidenceSummaryTranscript::NotReported,
        },
        cwd: match given(resume.resume_from_cwd) {
            Some(from) if is_same_path(from, cwd, disk.platform) => ResumeEvidenceSummaryCwd::Same,
            Some(_) => ResumeEvidenceSummaryCwd::Moved,
            None => ResumeEvidenceSummaryCwd::Unknown,
        },
        account: None,
        transcript_folder: None,
        transcript_messages: None,
        gone_check: None,
        previous_end: records.first().and_then(previous_end_of),
    };

    // A CLI does not read the conversations of another computer or distro.
    let place_row = records.iter().find_map(LineageRecord::row);
    if let (Some(place), Some(row)) = (spawn_place, place_row)
        && !is_same_cli_place(row.cli_target.as_deref(), place)
    {
        let verdict = if known.had_turns { Expired } else { NeverStarted };
        return assessed(verdict, Some(evidence), false);
    }
    let never_started = if known.had_turns {
        None
    } else {
        never_started_by_mark(records, agent_session_id)
    };
    let on_host = match spawn_place {
        Some(Some(CliPlace::Ssh(place))) => Some(place),
        _ => None,
    };
    if on_host.is_some() || known.newest_place.as_ref().is_some_and(CliPlace::is_ssh) {
        if let Some(mark) = never_started {
            return assessed(NeverStarted, Some(evidence), mark.prompt_owed);
        }
        let is_gone = match on_host {
            Some(place) => is_gone_on_host(agent, agent_session_id, &known.reported_host_paths, place).await,
            None => false,
        };
        return match (is_gone, known.had_turns) {
            (true, true) => assessed(Expired, Some(evidence), false),
            (true, false) => assessed(NeverStarted, Some(evidence), true),
            (false, _) => assessed(Unknown, Some(evidence), false),
        };
    }

    let place = known.newest_place.as_ref();
    if let Some(path) = checked_transcript {
        evidence.transcript = transcript_state(disk, path).await;
        if evidence.transcript == ResumeEvidenceSummaryTranscript::OnDisk
            && let Some(facts) = agent.describe_resume_transcript(path, cwd, place)
            && let Ok(ResumeTranscriptFacts { folder, messages }) = facts.await
        {
            evidence.transcript_folder = Some(folder);
            evidence.transcript_messages = Some(messages);
        }
    }
    let gone = GoneConversation {
        agent_session_id,
        reported_paths: &known.reported_paths,
        cwd,
        place,
    };
    if !known.had_turns {
        if let Some(mark) = never_started {
            return assessed(NeverStarted, Some(evidence), mark.prompt_owed);
        }
        if evidence.transcript != ResumeEvidenceSummaryTranscript::Missing {
            return assessed(Unknown, Some(evidence), false);
        }
        return match &known.first_report {
            Some(report) if report.transcript_path.is_empty() => assessed(Unknown, Some(evidence), false),
            Some(_) => assessed(NeverStarted, Some(evidence), false),
            None => match prove_gone(agent, gone).await {
                ConversationProof::Gone => assessed(NeverStarted, Some(evidence), true),
                ConversationProof::NotProven(refused_by) => {
                    evidence.gone_check = refused_by;
                    assessed(Unknown, Some(evidence), false)
                }
            },
        };
    }
    if is_marked_missing(records, agent_session_id)
        && is_every_path_missing(disk, &known.reported_paths).await
    {
        return assessed(Expired, Some(evidence), false);
    }
    if known.reported_paths.is_empty() && !agent.proves_conversation_gone_without_reported_path() {
        return assessed(Unknown, Some(evidence), false);
    }
    match prove_gone(agent, gone).await {
        ConversationProof::Gone => assessed(Expired, Some(evidence), false),
        ConversationProof::NotProven(refused_by) => {
            evidence.gone_check = refused_by;
            assessed(Unknown, Some(evidence), false)
        }
    }
}

fn given(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty())
}

/// Whether the last resume of this conversation was told by its CLI that there is no such conversation.
fn is_marked_missing(records: &[LineageRecord], agent_session_id: &str) -> bool {
    let retiring = records.first().and_then(LineageRecord::row);
    retiring.is_some_and(|record| {
        given(record.conversation_missing_at.as_deref()).is_some()
            && record.agent_session_id.as_deref() == Some(agent_session_id)
    })
}

async fn is_every_path_missing(disk: &SessionDisk, paths: &[String]) -> bool {
    let platform = disk.platform;
    let is_here = |path: &String| platform.is_absolute(path) && names_a_file_here(path, platform);
    if paths.is_empty() || !paths.iter().all(is_here) {
        return false;
    }
    let paths = paths.to_vec();
    disk.ask(move |files| paths.iter().all(|path| is_confirmed_missing(files, path)))
        .await
}

/// A mark that says the conversation never began.
#[derive(Clone, Copy)]
struct NeverStartedMark {
    prompt_owed: bool,
}

fn never_started_by_mark(records: &[LineageRecord], agent_session_id: &str) -> Option<NeverStartedMark> {
    let retiring = records.first().and_then(LineageRecord::row);
    if retiring.is_some_and(|record| given(record.launch_failed_at.as_deref()).is_some()) {
        return Some(NeverStartedMark { prompt_owed: false });
    }
    let minting = minting_record(records, agent_session_id)?;
    given(minting.agent_never_ran_at.as_deref()).map(|_| NeverStartedMark { prompt_owed: true })
}

async fn is_gone_on_host(
    agent: &dyn Agent,
    agent_session_id: &str,
    reported_host_paths: &[String],
    place: &SshCliPlace,
) -> bool {
    if place.files.is_none() || reported_host_paths.is_empty() {
        return false;
    }
    let Some(proof) = agent.prove_conversation_gone_on_host(agent_session_id, reported_host_paths, place)
    else {
        return false;
    };
    proof.await.unwrap_or_else(|error| {
        tracing::warn!(
            "[SESSION_LIFECYCLE] Host conversation-gone probe failed for {}: {}",
            short(agent_session_id),
            error.error().name.as_deref().unwrap_or("unknown")
        );
        false
    })
}

async fn prove_gone(agent: &dyn Agent, conversation: GoneConversation<'_>) -> ConversationProof {
    let Some(proof) = agent.prove_conversation_gone(conversation) else {
        return ConversationProof::NotProven(None);
    };
    proof.await.unwrap_or_else(|error| {
        tracing::warn!(
            "[SESSION_LIFECYCLE] Conversation-gone probe failed for {}: {error}",
            short(conversation.agent_session_id)
        );
        ConversationProof::NotProven(Some(ConversationGoneRefusal::Error))
    })
}

async fn transcript_state(disk: &SessionDisk, path: &str) -> ResumeEvidenceSummaryTranscript {
    let path = path.to_owned();
    match disk.ask(move |files| file_state_of(files, &path)).await {
        FileState::Present => ResumeEvidenceSummaryTranscript::OnDisk,
        FileState::Missing => ResumeEvidenceSummaryTranscript::Missing,
        FileState::Unknown => ResumeEvidenceSummaryTranscript::Unknown,
    }
}

/// The sessions of one conversation, and where to read about them.
#[derive(Clone, Copy)]
pub struct Lineage<'a> {
    pub agent: &'a dyn Agent,
    pub disk: &'a SessionDisk,
    pub agent_session_id: &'a str,
    pub records: &'a [LineageRecord],
    pub project_path: &'a str,
}

/// What an agent said about a conversation.
struct AgentReport {
    source: ResumeEvidenceSummaryAgentReport,
    /// Empty when it named none.
    transcript_path: String,
}

#[derive(Default)]
struct LineageEvidence {
    had_turns: bool,
    first_report: Option<AgentReport>,
    /// Every transcript that was named, as this computer has to write its path.
    reported_paths: Vec<String>,
    /// The same, as the host writes it, for a session that ran on one.
    reported_host_paths: Vec<String>,
    /// Where the CLI of the first record ran.
    newest_place: Option<CliPlace>,
}

fn add_path(paths: &mut Vec<String>, path: String) {
    if !path.is_empty() && !paths.contains(&path) {
        paths.push(path);
    }
}

impl Lineage<'_> {
    /// Whether any of the sessions had a turn.
    pub async fn had_turns(&self) -> bool {
        self.evidence().await.had_turns
    }

    /// Whether transcripts were named and every one is proven missing.
    pub async fn transcripts_are_missing(&self) -> bool {
        is_every_path_missing(self.disk, &self.evidence().await.reported_paths).await
    }

    async fn evidence(&self) -> LineageEvidence {
        let platform = self.disk.platform;
        let mut known = LineageEvidence {
            newest_place: self.records.first().and_then(LineageRecord::place),
            ..LineageEvidence::default()
        };
        for record in self.records {
            let place = record.place();
            let on_host = place.as_ref().is_some_and(CliPlace::is_ssh);
            let here = |path: &str| host_path_for_target(path, place.as_ref(), platform);
            if let Some(row) = record.row() {
                known.had_turns |= row_had_turns(row);
                if let Some(path) = given(row.transcript_path.as_deref()) {
                    add_path(&mut known.reported_paths, here(path));
                    if on_host {
                        add_path(&mut known.reported_host_paths, path.to_owned());
                    }
                }
            }
            let Some((source, report)) = self.report_of(record.id()).await else {
                continue;
            };
            known.had_turns |= report.had_turns;
            let transcript_path = given(Some(&report.transcript_path)).map(here).unwrap_or_default();
            add_path(&mut known.reported_paths, transcript_path.clone());
            if on_host {
                add_path(&mut known.reported_host_paths, report.transcript_path);
            }
            known.first_report.get_or_insert(AgentReport {
                source,
                transcript_path,
            });
        }
        known
    }

    /// What the files of one session say: its status line, or else its hooks.
    async fn report_of(&self, record_id: &str) -> Option<(ResumeEvidenceSummaryAgentReport, SessionReport)> {
        let status_file = self.agent.status_file()?;
        let paths = self.disk.output_paths(self.project_path, record_id);
        let status = self.disk.read_text(paths.status_output_path).await;
        let status = status.and_then(|status| {
            let usage = status_file.parse_status(&status)?;
            let is_other = usage.session_id.is_some_and(|id| id != self.agent_session_id);
            let transcript_path = usage
                .transcript_path
                .filter(|path| !path.is_empty() && !is_other)?;
            let (window, cost) = (usage.context_window, usage.cost);
            let numbers = [
                window.used_tokens,
                window.total_input_tokens,
                window.total_output_tokens,
                cost.total_cost_usd,
            ];
            Some(SessionReport {
                transcript_path,
                had_turns: numbers.into_iter().any(is_above_zero),
            })
        });
        if let Some(report) = status {
            return Some((ResumeEvidenceSummaryAgentReport::Status, report));
        }
        let events = self.disk.read_text(paths.events_output_path).await?;
        let report = session_start_report(&events)?;
        Some((ResumeEvidenceSummaryAgentReport::SessionStart, report))
    }
}

/// What one session's files say about its conversation.
#[derive(Debug, PartialEq)]
struct SessionReport {
    transcript_path: String,
    had_turns: bool,
}

/// What the conversation is asked again: the prompt of its oldest session.
#[must_use]
pub fn owed_prompt_of(lineage: &[LineageRecord]) -> Option<&str> {
    lineage.last()?.row()?.prompt.as_deref()
}

/// The session that began the conversation.
fn minting_record<'a>(records: &'a [LineageRecord], agent_session_id: &str) -> Option<&'a SessionRecord> {
    let rows = records.iter().filter_map(LineageRecord::row);
    rows.filter(|row| row.agent_session_id.as_deref() == Some(agent_session_id))
        .reduce(|minting, row| {
            let (started, first) = (&row.started_at, &minting.started_at);
            if started.is_empty() || first.is_empty() || started <= first {
                row
            } else {
                minting
            }
        })
}

fn previous_end_of(record: &LineageRecord) -> Option<ResumedSessionEnd> {
    let record = record.row()?;
    let OrUnknown::Known(status) = &record.status else {
        return None;
    };
    Some(match status {
        SessionRecordStatus::Suspended => match &record.suspended_by {
            Some(OrUnknown::Known(SuspendedBy::User)) => ResumedSessionEnd::PausedUser,
            Some(OrUnknown::Known(SuspendedBy::System)) => ResumedSessionEnd::PausedSystem,
            Some(OrUnknown::Known(SuspendedBy::Auto)) => ResumedSessionEnd::PausedAuto,
            Some(OrUnknown::Known(SuspendedBy::LowMemory)) => ResumedSessionEnd::PausedLowMemory,
            Some(OrUnknown::Unknown(_)) | None => ResumedSessionEnd::Paused,
        },
        SessionRecordStatus::Exited => match record.exit_code {
            None => ResumedSessionEnd::Exited,
            Some(Number::ZERO) => ResumedSessionEnd::ExitedOk,
            Some(_) => ResumedSessionEnd::ExitedError,
        },
        SessionRecordStatus::Orphaned => ResumedSessionEnd::Orphaned,
        SessionRecordStatus::Running => ResumedSessionEnd::Running,
        SessionRecordStatus::Queued => ResumedSessionEnd::Queued,
    })
}

fn is_above_zero(number: Number) -> bool {
    number.get() > 0.0
}

fn row_had_turns(record: &SessionRecord) -> bool {
    let numbers = [
        record.total_input_tokens,
        record.total_output_tokens,
        record.total_cost_usd,
    ];
    numbers.into_iter().flatten().any(is_above_zero)
}

/// What a session's hooks say. Any hook but a start or an end means that the agent had a turn.
fn session_start_report(events: &str) -> Option<SessionReport> {
    let mut transcript_path = None;
    for line in events.split('\n').map(js::trim).filter(|line| !line.is_empty()) {
        let Some(event) = parse_line(line) else {
            continue;
        };
        // Reading a member of null throws in the original, and the session then has nothing to say.
        if event.is_null() {
            return None;
        }
        let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
        match kind {
            "session_end" => {}
            "session_start" if transcript_path.is_none() => {
                let context = event.get("hookContext").and_then(Value::as_str);
                transcript_path = context.and_then(parse_line).and_then(|context| {
                    let path = context.get("transcript_path")?.as_str()?;
                    given(Some(path)).map(str::to_owned)
                });
            }
            "session_start" => {}
            _ => {
                return Some(SessionReport {
                    transcript_path: transcript_path.unwrap_or_default(),
                    had_turns: true,
                });
            }
        }
    }
    Some(SessionReport {
        transcript_path: transcript_path?,
        had_turns: false,
    })
}

/// `JSON.parse(line)`. A hook's text that was cut in the middle of an emoji holds `\ud83d`, which `serde_json`
/// refuses, so a line that does not parse is read again with each such half as `\ufffd`.
fn parse_line(line: &str) -> Option<Value> {
    serde_json::from_str(line)
        .or_else(|_| serde_json::from_str(&without_half_pairs(line)))
        .ok()
}

fn without_half_pairs(text: &str) -> String {
    let unit_at = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut whole = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = text[at..].find('\\') {
        whole.push_str(&text[at..at + found]);
        at += found;
        let taken = match (unit_at(at), unit_at(at + 6)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                whole.push_str("\\ufffd");
                at += 6;
                continue;
            }
            // The escaped character may be a backslash itself.
            _ => 1 + text[at + 1..].chars().next().map_or(0, char::len_utf8),
        };
        whole.push_str(&text[at..at + taken]);
        at += taken;
    }
    whole.push_str(&text[at..]);
    whole
}
