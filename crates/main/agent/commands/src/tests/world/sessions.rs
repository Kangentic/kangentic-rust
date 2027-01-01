//! What the commands about sessions ask of the app: the agents with their conversations, the search worker, and the
//! numbers.

use std::io;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_app_access::PartError;
use kangentic_artifacts::artifacts::outside::{Agents, ArtifactAgent};
use kangentic_db_repositories::{AttachmentFiles, WorkflowRepository};
use kangentic_remote_hosts::error::{HostError, Result as HostResult};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::PathPresence;
use kangentic_retrieval_index::remote_targets::RemoteExecutionAgents;
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_shared_types::{
    GitTaskChangesResult, ResolvedExecutionTarget, TaskReport, UsageDashboardStats,
    UsageStatsScope, UsageTimePeriod, Workflow,
};
use kangentic_workflows::{WorkflowError, workflow_title_key};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::disk::Disk;
use super::{Said, World};
use crate::app::{
    AgentHistories, AgentSlots, AgentSlotsReading, HistoryAgent, SessionFiles, StoredConversation,
    TaskReportOptions, TaskReports, Usage,
};
use crate::retrieval::StructuredTranscript;
use crate::sessions::structured_transcript::ReadError;
use crate::{
    CommandError, ConversationReader, ParsedTranscript, SavedConversation, SavedFrom,
    render_structured_transcript,
};

/// The agents of the original that the recordings name: name, session type, display name, and whether the app reads
/// its conversations.
const AGENTS: [(&str, &str, &str, bool); 4] = [
    ("claude", "claude_agent", "Claude Code", true),
    ("codex", "codex_agent", "Codex CLI", true),
    ("droid", "droid_agent", "Droid", true),
    ("warp", "warp_agent", "Oz CLI", false),
];

fn agent_of(session_type: &str) -> Option<HistoryAgent> {
    let known = AGENTS.iter().find(|(_, known, ..)| *known == session_type);
    known.map(|(name, _, display_name, reads_transcripts)| HistoryAgent {
        name: (*name).to_owned(),
        display_name: (*display_name).to_owned(),
        reads_transcripts: *reads_transcripts,
    })
}

struct KnownAgent(&'static str, bool);

#[async_trait]
impl ArtifactAgent for KnownAgent {
    fn session_type(&self) -> String {
        self.0.to_owned()
    }

    fn reads_transcripts(&self) -> bool {
        self.1
    }

    fn publishes_artifacts(&self) -> bool {
        panic!("not asked")
    }

    fn remote_cli_name(&self) -> Option<String> {
        panic!("not asked")
    }

    async fn is_installed(&self, _: Option<&str>) -> Result<bool, PartError> {
        panic!("not asked")
    }
}

impl Agents for Said {
    fn get(&self, name: &str) -> Option<Arc<dyn ArtifactAgent>> {
        let known = AGENTS.iter().find(|(known, ..)| *known == name);
        known.map(|(_, session_type, _, reads)| Arc::new(KnownAgent(session_type, *reads)) as _)
    }

    fn names(&self) -> Vec<String> {
        AGENTS.iter().map(|(name, ..)| (*name).to_owned()).collect()
    }
}

/// No agent has looked at a server yet.
impl RemoteExecutionAgents for World {
    fn names(&self) -> Vec<String> {
        Vec::new()
    }

    fn known_targets(&self, _: &str) -> Vec<(String, ResolvedExecutionTarget)> {
        Vec::new()
    }

    fn adopt_targets(&self, _: &str, _: Vec<(String, ResolvedExecutionTarget)>) {
        panic!("not asked")
    }
}

fn asked_of_agent(what: &str, session_type: &str, conversation: &StoredConversation) -> Value {
    let place = conversation.place.as_ref().map(|place| match place {
        CliPlace::Ssh(place) => ["ssh", &place.host_id],
        CliPlace::Wsl(place) => ["wsl", &place.distro],
    });
    json!([
        what,
        session_type,
        conversation.agent_session_id,
        conversation.cwd,
        place,
        conversation.reported_path
    ])
}

impl AgentHistories for World {
    fn agent(&self, session_type: &str) -> Option<HistoryAgent> {
        agent_of(session_type)
    }

    fn locate<'a>(
        &'a self,
        session_type: &'a str,
        conversation: &'a StoredConversation,
    ) -> LocalBoxFuture<'a, Result<Option<String>, CommandError>> {
        Box::pin(async move {
            self.note_wait(asked_of_agent("locate", session_type, conversation))
                .await;
            self.during();
            match self.entry("located", &conversation.agent_session_id) {
                None => Ok(None),
                Some(Value::String(path)) => Ok(Some(path)),
                Some(failed) => Err(CommandError::App(failed["error"].as_str().unwrap().into())),
            }
        })
    }
}

impl ConversationReader for Said {
    fn agent(&self, session_type: &str) -> Option<HistoryAgent> {
        agent_of(session_type)
    }

    fn parse(
        &self,
        session_type: &str,
        conversation: StoredConversation,
    ) -> Later<Result<ParsedTranscript, ReadError>> {
        let (said, asked) = (
            self.clone(),
            asked_of_agent("parse", session_type, &conversation),
        );
        Box::pin(async move {
            said.note_wait(asked).await;
            if let Some(error) = said.entry("conversation", "error") {
                return Err(error.as_str().unwrap().into());
            }
            let entries = said.entry("conversation", "entries");
            let path = said.entry("conversation", "path");
            Ok(ParsedTranscript {
                // None of them is long enough to be cut.
                entries: entries.map_or_else(Arc::default, |entries| {
                    Arc::new(serde_json::from_value(entries).unwrap())
                }),
                source_path: path.and_then(|path| path.as_str().map(str::to_owned)),
            })
        })
    }

    fn saved(&self, agent_session_id: &str) -> Later<Result<Option<SavedConversation>, ReadError>> {
        let (said, asked) = (self.clone(), json!(["saved", agent_session_id]));
        Box::pin(async move {
            said.note_wait(asked).await;
            let saved = said.entry("conversation", "saved");
            Ok(saved.map(|saved| SavedConversation {
                entries: Arc::new(serde_json::from_value(saved["entries"].clone()).unwrap()),
                from: match saved["source"].as_str().unwrap() {
                    "archive" => SavedFrom::Archive,
                    _ => SavedFrom::Index,
                },
            }))
        })
    }
}

fn worker_failure(message: impl ToString) -> CallError {
    CallError::Failed(WorkerFailure {
        message: message.to_string(),
        name: None,
        code: None,
    })
}

/// The search worker.
impl RetrievalCalls for Said {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        assert_eq!(timeout, CallTimeout::Interactive);
        let said = self.clone();
        Box::pin(async move {
            said.note_wait(json!(["ask", method, params])).await;
            if let Some(error) = said
                .part::<Option<String>>("noWorker")
                .filter(|error| !error.is_empty())
            {
                return Err(worker_failure(error));
            }
            let known = |name: &str| said.part::<Option<Value>>(name);
            match method {
                "sessions.summaries" => Ok(known("summaries").unwrap_or_else(|| json!({}))),
                "usage.taskSubagents" => Ok(known("subagents")
                    .unwrap_or_else(|| json!({ "bySubagentType": [], "fanOuts": [] }))),
                "transcript.structured" => {
                    let asked: StructuredTranscript = serde_json::from_value(params).unwrap();
                    let answer =
                        render_structured_transcript(&asked.request, &said, Platform::Windows)
                            .await;
                    answer.map(|answer| json!(answer)).map_err(worker_failure)
                }
                other => panic!("no method {other}"),
            }
        })
    }

    fn notify_running(&self, _: &'static str, _: Value) {
        panic!("not asked")
    }

    fn unavailable_reason(&self) -> Option<String> {
        panic!("not asked")
    }
}

/// A part of the world that is an error when it is a text, and when it is not there.
fn or_failure<T: DeserializeOwned>(said: &Said, part: &str, what: &str) -> Result<T, CommandError> {
    match said.part::<Option<Value>>(part) {
        None => Err(CommandError::App(format!("No {what}.").into())),
        Some(Value::String(error)) => Err(CommandError::App(error.into())),
        Some(value) => Ok(serde_json::from_value(value).unwrap()),
    }
}

impl Usage for World {
    fn dashboard(
        &self,
        scope: UsageStatsScope,
        period: UsageTimePeriod,
    ) -> LocalBoxFuture<'_, Result<UsageDashboardStats, CommandError>> {
        Box::pin(async move {
            self.note_wait(json!(["usage", scope, period])).await;
            or_failure(self, "usage", "usage")
        })
    }
}

impl AgentSlots for World {
    fn read(&self) -> AgentSlotsReading {
        let slots: Option<Value> = self.part("slots");
        let slots = slots.unwrap_or_else(|| json!({ "running": 0, "queued": 0, "cap": 8 }));
        let count = |name: &str| {
            slots[name]
                .as_u64()
                .map(|count| usize::try_from(count).unwrap())
        };
        AgentSlotsReading {
            running: count("running").unwrap(),
            queued: count("queued").unwrap(),
            cap: count("cap"),
        }
    }
}

impl TaskReports for World {
    fn read<'a>(
        &'a self,
        task_id: &'a str,
        options: TaskReportOptions,
    ) -> LocalBoxFuture<'a, Result<TaskReport, CommandError>> {
        Box::pin(async move {
            let TaskReportOptions {
                commit_limit,
                without_ledger,
                without_index,
            } = options;
            self.note_wait(json!([
                "report",
                task_id,
                commit_limit,
                without_ledger,
                without_index
            ]))
            .await;
            or_failure(self, "report", "report")
        })
    }

    fn changes<'a>(
        &'a self,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<GitTaskChangesResult, CommandError>> {
        Box::pin(async move {
            self.note_wait(json!(["changes", task_id])).await;
            or_failure(self, "taskChanges", "changes")
        })
    }
}

impl SessionFiles for Disk {
    fn exists(&self, path: &str) -> bool {
        AttachmentFiles::size(self, path).is_ok()
    }

    fn size<'a>(&'a self, path: &'a str) -> LocalBoxFuture<'a, io::Result<u64>> {
        Box::pin(async move { AttachmentFiles::size(self, path) })
    }

    fn read<'a>(
        &'a self,
        path: &'a str,
        start: u64,
        most: u64,
    ) -> LocalBoxFuture<'a, io::Result<Vec<u8>>> {
        Box::pin(async move {
            let bytes = AttachmentFiles::read(self, path)?.into_iter();
            let (start, most) = (
                usize::try_from(start).unwrap(),
                usize::try_from(most).unwrap(),
            );
            Ok(bytes.skip(start).take(most).collect())
        })
    }
}

/// Whether the host has each of the files. It has none unless the world says so.
pub(super) async fn host_presence(said: Said, paths: Vec<String>) -> HostResult<Vec<PathPresence>> {
    said.note_wait(json!(["path-presence", paths])).await;
    match said.entry("host", "presence") {
        None => Ok(paths.iter().map(|_| PathPresence::Absent).collect()),
        Some(Value::String(error)) => Err(HostError::new(error)),
        Some(presence) => Ok(serde_json::from_value(presence).unwrap()),
    }
}

impl World {
    /// `resolveWorkflow`, which `kangentic-workflows` compares with the original.
    pub(super) fn workflow_named(&self, selector: &str) -> Result<Workflow, CommandError> {
        let workflows = WorkflowRepository::new(&self.databases["a"], &*self.stamps, self);
        if let Some(workflow) = workflows.get_by_id(selector.trim())? {
            return Ok(workflow);
        }
        let mut matches = workflows.list_all()?;
        matches
            .retain(|workflow| workflow_title_key(&workflow.title) == workflow_title_key(selector));
        let refusal = match matches.len() {
            0 => format!(
                "No workflow \"{selector}\" in this project. List them with kangentic_list_workflows."
            ),
            1 => return Ok(matches.remove(0)),
            _ => format!("More than one workflow is named \"{selector}\". Use its id."),
        };
        Err(CommandError::Workflow(WorkflowError::Request(refusal)))
    }
}
