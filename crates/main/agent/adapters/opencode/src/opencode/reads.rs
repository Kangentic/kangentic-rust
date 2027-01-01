//! How `opencode-adapter.ts` reads a conversation: from OpenCode's database, from its server, from the copy a host
//! exported, or by asking the CLI in a distro.
//!
//! What is not `async` here reads files and blocks.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, cli_path_for_target, place_from_stored, remote_export_path,
    target_of_place,
};
use kangentic_agent_launch::conversation::{
    MAX_PARSE_SOURCE_BYTES, TranscriptPageRead, TranscriptPageReadRequest, cap_to_newest_entries,
};
use kangentic_shared_types::{
    Number, RemoteTranscriptSnapshot, ResolvedExecutionTarget, StoredCliTarget, SubmissionContext,
    TranscriptEntry, TranscriptPageUnavailableReason, TranscriptSystemSubtype,
    TranscriptToolCounts, TranscriptUsage,
};
use tokio::task::spawn_blocking;

use super::adapter::OpenCodeAdapter;
use super::distro::{distro_session_export_args, is_open_code_session_id};
use super::export::{
    open_code_export_from, open_code_export_tool_counts, open_code_export_tool_result_tokens,
    open_code_export_usage, read_open_code_export_file,
};
use super::history::OpenCodeStore;
use super::messages::{OpenCodeRemoteMessageEntry, map_open_code_remote_entries};
use super::remote::fetch_open_code_session_messages;
use super::remote_v2::{
    OpenCodeV2Paging, fetch_open_code_v2_session_messages, map_open_code_v2_messages,
};
use super::subagents::{ParsedSubagentUsage, SubagentTranscriptSignature};
use super::submitted::find_open_code_submitted_text_in_messages;
use super::transcript::OpenCodeTranscriptWindow;
use super::version::is_open_code_v2;
use crate::spawn::{ParsedTranscript, RemoteProgramRun, full};
use crate::store::TimeWindow;

/// `OpenCodeTranscriptReadInput`: whose conversation to read, and where.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenCodeTranscriptInput<'a> {
    pub agent_session_id: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub place: Option<&'a CliPlace>,
    pub window: TimeWindow,
}

/// `ParsedTranscriptWindow` of `agent-adapter.ts`
#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeParsedWindow {
    pub window: OpenCodeTranscriptWindow,
    pub source_path: Option<String>,
}

fn capped(entries: Vec<TranscriptEntry>) -> Vec<TranscriptEntry> {
    cap_to_newest_entries(entries, MAX_PARSE_SOURCE_BYTES)
}

/// The notice before a conversation whose server was not asked for all of it.
fn earlier_messages_notice(session_id: &str, first: &TranscriptEntry) -> Option<TranscriptEntry> {
    let (TranscriptEntry::User { ts, .. }
    | TranscriptEntry::Assistant { ts, .. }
    | TranscriptEntry::ToolResult { ts, .. }) = first
    else {
        return None;
    };
    Some(TranscriptEntry::System {
        uuid: format!("kangentic-truncated:{session_id}:server"),
        ts: *ts,
        ts_precision: None,
        subtype: TranscriptSystemSubtype::Truncated.into(),
        text: "Earlier messages of this conversation are not shown. The server was not asked for them."
            .to_owned(),
        origin: None,
        earlier_history: None,
    })
}

impl OpenCodeAdapter {
    fn export_path(
        &self,
        place: Option<&CliPlace>,
        agent_session_id: Option<&str>,
    ) -> Option<String> {
        remote_export_path(place, Self::NAME, agent_session_id, self.services.platform)
    }

    fn read_export(&self, path: &str) -> Vec<OpenCodeRemoteMessageEntry> {
        read_open_code_export_file(&*self.services.disk, path)
    }

    /// `localSessionId(input)`: only for a session of this computer.
    fn local_session_id<'a>(&self, input: &OpenCodeTranscriptInput<'a>) -> Option<&'a str> {
        let agent_session_id = full(input.agent_session_id).filter(|_| input.place.is_none())?;
        let is_remote = full(input.cwd).is_some_and(|cwd| self.is_remote(cwd));
        (!is_remote).then_some(agent_session_id)
    }

    /// `locateSessionHistoryFile(agentSessionId, cwd, place)`
    #[must_use]
    pub fn locate_session_history_file(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Option<String> {
        if self.is_remote(cwd) {
            return None;
        }
        if let Some(exported) = self.export_path(place, Some(agent_session_id)) {
            return self.services.disk.exists(&exported).then_some(exported);
        }
        if place.is_some() {
            return None;
        }
        self.store.locate(&self.database_path(), agent_session_id)
    }

    /// `remoteTranscriptSnapshot(options)`: the command that prints a conversation on its host. `run_program` runs a
    /// program there, and answers `None` when it could not. `None` too while the host's version cannot be read.
    pub async fn remote_transcript_snapshot<Run>(
        &self,
        agent_session_id: &str,
        cwd: &str,
        cli_target: &StoredCliTarget,
        run_program: impl FnOnce(String, Vec<String>) -> Run,
    ) -> Option<RemoteTranscriptSnapshot>
    where
        Run: Future<Output = Option<RemoteProgramRun>> + Send + 'static,
    {
        let place = place_from_stored(cli_target).filter(CliPlace::is_ssh)?;
        let local_path = self.export_path(Some(&place), Some(agent_session_id))?;
        if !is_open_code_session_id(agent_session_id) {
            return None;
        }
        let file = place
            .linux_cli_path()
            .unwrap_or(Self::REMOTE_CLI_NAME)
            .to_owned();
        let target = CliTarget::new(place, file.clone());
        let read_version = || {
            let run = run_program(file.clone(), vec!["--version".to_owned()]);
            async move {
                let run = run.await?;
                (run.code == Some(0)).then_some(run.stdout)
            }
        };
        let is_version_2 = self.distros.is_version_2_by(&target, read_version).await?;
        Some(RemoteTranscriptSnapshot {
            file,
            args: distro_session_export_args(agent_session_id, is_version_2),
            cwd: cli_path_for_target(cwd, Some(target.place()), self.services.platform),
            local_path,
        })
    }

    /// `parseRemoteTranscript(target, agentSessionId)`. A server whose version is not known is asked as OpenCode 1
    /// first, until it has once answered as OpenCode 2.
    async fn parse_remote_transcript(
        &self,
        target: &ResolvedExecutionTarget,
        agent_session_id: &str,
    ) -> ParsedTranscript {
        let http = &*self.services.http;
        let url = &target.url;
        let version = self.detector.cached_version(None);
        let ask_v1_first = match &version {
            None => !self.open_code_2_servers().contains(url),
            Some(version) => !is_open_code_v2(Some(version)),
        };
        if ask_v1_first {
            let messages = fetch_open_code_session_messages(http, target, agent_session_id).await;
            if version.is_some() || !messages.is_empty() {
                return ParsedTranscript {
                    entries: capped(map_open_code_remote_entries(&messages, self.now())),
                    source_path: Some(format!("{url}/session/{agent_session_id}/message")),
                    total_position: None,
                };
            }
        }
        let paging = OpenCodeV2Paging::default();
        let read =
            fetch_open_code_v2_session_messages(http, target, agent_session_id, paging).await;
        if version.is_none() {
            let mut servers = self.open_code_2_servers();
            if read.messages.is_empty() {
                servers.remove(url);
            } else {
                servers.insert(url.clone());
            }
        }
        let mut entries = capped(map_open_code_v2_messages(&read.messages, self.now()));
        let first = entries.first().filter(|_| !read.complete);
        if let Some(notice) =
            first.and_then(|first| earlier_messages_notice(agent_session_id, first))
        {
            entries.insert(0, notice);
        }
        ParsedTranscript {
            entries,
            source_path: Some(format!("{url}/api/session/{agent_session_id}/message")),
            total_position: None,
        }
    }

    /// `parseTranscript(agentSessionId, cwd, place)`
    pub async fn parse_transcript(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> ParsedTranscript {
        let remote_target = self.remote_targets().get(cwd).cloned();
        if let Some(target) = remote_target {
            return self
                .parse_remote_transcript(&target, agent_session_id)
                .await;
        }
        if let Some(path) = self.export_path(place, Some(agent_session_id)) {
            let (disk, now) = (Arc::clone(&self.services.disk), self.now());
            let read = spawn_blocking(move || {
                let messages = read_open_code_export_file(&*disk, &path);
                ParsedTranscript {
                    entries: capped(map_open_code_remote_entries(&messages, now)),
                    source_path: (!messages.is_empty()).then_some(path),
                    total_position: None,
                }
            });
            return read.await.unwrap_or_default();
        }
        if let Some(CliPlace::Wsl(distro)) = place {
            let Some(target) = place.and_then(target_of_place) else {
                return ParsedTranscript::default();
            };
            let messages = self.distros.export(&target, agent_session_id, cwd).await;
            let now = self.now();
            let entries =
                spawn_blocking(move || capped(map_open_code_remote_entries(&messages, now)));
            let program = target.linux_cli_path();
            return ParsedTranscript {
                entries: entries.await.unwrap_or_default(),
                source_path: Some(format!(
                    "{program} export {agent_session_id} (WSL: {})",
                    distro.distro
                )),
                total_position: None,
            };
        }
        // As the original does, this also reads this computer's database for a host's session with an odd id.
        let (store, database) = (Arc::clone(&self.store), self.database_path());
        let agent_session_id = agent_session_id.to_owned();
        let read = spawn_blocking(move || {
            let tail = store.tail(&database, &agent_session_id, MAX_PARSE_SOURCE_BYTES);
            ParsedTranscript {
                entries: tail.entries,
                source_path: Some(database),
                total_position: Some(Number::from(tail.total_position)),
            }
        });
        read.await.unwrap_or_default()
    }

    fn read_where_it_is<T>(
        &self,
        input: &OpenCodeTranscriptInput<'_>,
        from_export: impl FnOnce(&[OpenCodeRemoteMessageEntry]) -> Option<T>,
        from_store: impl FnOnce(&OpenCodeStore, &str, &str) -> Option<T>,
    ) -> Option<T> {
        if let Some(path) = self.export_path(input.place, input.agent_session_id) {
            return from_export(&self.read_export(&path));
        }
        let agent_session_id = self.local_session_id(input)?;
        from_store(&self.store, &self.database_path(), agent_session_id)
    }

    /// `transcriptUsage(input)`
    #[must_use]
    pub fn transcript_usage(&self, input: &OpenCodeTranscriptInput<'_>) -> Option<TranscriptUsage> {
        self.read_where_it_is(
            input,
            open_code_export_usage,
            OpenCodeStore::transcript_usage,
        )
    }

    /// `transcriptToolCounts(input)`
    #[must_use]
    pub fn transcript_tool_counts(
        &self,
        input: &OpenCodeTranscriptInput<'_>,
    ) -> Option<TranscriptToolCounts> {
        self.read_where_it_is(
            input,
            |messages| open_code_export_tool_counts(messages, input.window),
            |store, database, id| store.tool_counts(database, id, input.window),
        )
    }

    /// `transcriptToolResultTokens(input)`
    #[must_use]
    pub fn transcript_tool_result_tokens(
        &self,
        input: &OpenCodeTranscriptInput<'_>,
    ) -> Option<IndexMap<String, Number>> {
        self.read_where_it_is(
            input,
            |messages| Some(open_code_export_tool_result_tokens(messages, input.window)),
            |store, database, id| store.tool_result_tokens(database, id, input.window),
        )
    }

    /// `statSubagentTranscripts(agentSessionId, cwd, place)`
    #[must_use]
    pub fn subagent_signature(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> Option<SubagentTranscriptSignature> {
        let agent_session_id = self.local_session_id(&OpenCodeTranscriptInput {
            agent_session_id: Some(agent_session_id),
            cwd: Some(cwd),
            place,
            ..OpenCodeTranscriptInput::default()
        })?;
        self.store
            .subagent_signature(&self.database_path(), agent_session_id)
    }

    /// `parseSubagentUsage(agentSessionId, cwd, place)`: whole and empty for a session elsewhere.
    #[must_use]
    pub fn subagent_usage(
        &self,
        agent_session_id: &str,
        cwd: &str,
        place: Option<&CliPlace>,
    ) -> ParsedSubagentUsage {
        let input = OpenCodeTranscriptInput {
            agent_session_id: Some(agent_session_id),
            cwd: Some(cwd),
            place,
            ..OpenCodeTranscriptInput::default()
        };
        let source_path = self.database_path();
        match self.local_session_id(&input) {
            Some(agent_session_id) => self.store.subagent_usage(&source_path, agent_session_id),
            None => ParsedSubagentUsage {
                directory_present: false,
                complete: true,
                source_path,
                turns: Vec::new(),
                spawn_links: Vec::new(),
            },
        }
    }

    /// `parseTranscriptWindow(agentSessionId, cwd, startByte, maxBytes, _, place)`. The copy of a host's export is
    /// always one window.
    #[must_use]
    pub fn parse_transcript_window(
        &self,
        agent_session_id: &str,
        cwd: &str,
        (start_byte, max_bytes): (u64, u64),
        place: Option<&CliPlace>,
    ) -> OpenCodeParsedWindow {
        let nothing = OpenCodeParsedWindow {
            window: OpenCodeTranscriptWindow {
                entries: Vec::new(),
                next_byte_offset: start_byte,
                total_bytes: 0,
                first_byte_offset: start_byte,
                end_byte: start_byte,
            },
            source_path: None,
        };
        if let Some(path) = self.export_path(place, Some(agent_session_id)) {
            let messages = self.read_export(&path);
            if messages.is_empty() {
                return nothing;
            }
            let part = open_code_export_from(&messages, start_byte);
            let window = OpenCodeTranscriptWindow {
                entries: map_open_code_remote_entries(part.messages, self.now()),
                next_byte_offset: start_byte.max(part.total_position),
                total_bytes: part.total_position,
                first_byte_offset: part.first_position,
                end_byte: part.total_position,
            };
            return OpenCodeParsedWindow {
                window,
                source_path: Some(path),
            };
        }
        let input = OpenCodeTranscriptInput {
            agent_session_id: Some(agent_session_id),
            cwd: Some(cwd),
            place,
            ..OpenCodeTranscriptInput::default()
        };
        let Some(agent_session_id) = self.local_session_id(&input) else {
            return nothing;
        };
        let database = self.database_path();
        OpenCodeParsedWindow {
            window: self
                .store
                .window(&database, agent_session_id, start_byte, max_bytes),
            source_path: Some(database),
        }
    }

    /// `readTranscriptPage(agentSessionId, cwd, request, place)`
    #[must_use]
    pub fn read_transcript_page(
        &self,
        agent_session_id: &str,
        cwd: &str,
        request: &TranscriptPageReadRequest,
        place: Option<&CliPlace>,
    ) -> TranscriptPageRead {
        if self.is_remote(cwd) || place.is_some() {
            return TranscriptPageRead::Unavailable(
                TranscriptPageUnavailableReason::UnsupportedAgent,
            );
        }
        self.store
            .page(&self.database_path(), agent_session_id, request)
    }

    /// `createOpenCodeCommandInjectionVerifier()`: whether a text the app typed became a message of the session.
    /// `None` for a paste, which `getSubmissionVerifier` has no verifier for.
    pub async fn verify_submission(&self, context: &SubmissionContext) -> Option<bool> {
        let SubmissionContext::CommandInjection {
            text,
            agent_session_id,
            cwd,
            cli_target,
            sent_at,
            ..
        } = context
        else {
            return None;
        };
        let Some(agent_session_id) = full(agent_session_id.as_deref()) else {
            return Some(false);
        };
        if let Some(stored) = cli_target.as_ref().and_then(Option::as_ref) {
            let target = place_from_stored(stored).as_ref().and_then(target_of_place);
            let (Some(target), Some(cwd)) = (target, full(cwd.as_deref())) else {
                return Some(false);
            };
            let messages = self.distros.export(&target, agent_session_id, cwd).await;
            // As in the original, a text without a time counts as sent once the export is here.
            let sent_at = sent_at.unwrap_or_else(|| self.now());
            return Some(find_open_code_submitted_text_in_messages(
                &messages, text, sent_at,
            ));
        }
        let sent_at = sent_at.unwrap_or_else(|| self.now());
        let (store, database) = (Arc::clone(&self.store), self.database_path());
        let (agent_session_id, text) = (agent_session_id.to_owned(), text.clone());
        let found = spawn_blocking(move || {
            store.holds_submitted_text(&database, &agent_session_id, &text, sent_at)
        });
        Some(found.await.unwrap_or(false))
    }
}
