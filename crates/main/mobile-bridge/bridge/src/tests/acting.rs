//! What a phone does to the made-up app: moves, starts, messages, files and tools.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::CommandResponse;
use kangentic_agent_common::agent::cli::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::outside::Clock;
use kangentic_git_worktrees::git::local_only_commits::LocalBranch;
use kangentic_ipc_handlers::command_terminals::CommandTerminalStartError;
use kangentic_mobile_bridge_relay::uploads::paste::{
    PastePlace, PasteSessions, Pasting, SessionPathContext,
};
use kangentic_mobile_bridge_relay::uploads::store::{
    HostCopying, ProjectHosts, UploadStore, UploadStoreParts,
};
use kangentic_protocol::crypto::random::{RandomError, RandomSource};
use kangentic_protocol::wire::payloads::StartSessionOutcome;
use kangentic_shared_types::{
    CommandTerminalHistoryEntry, GitPendingChangesResult, PastedImageCapability,
    SpawnTransientSessionResult, StoredCliTarget,
};
use kangentic_workflows::app::Projects;
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;

use super::world::{Worker, World, or_gone, read};
use crate::app::Asked;
use crate::phone_tasks::{
    Held, MessageToHold, PauseOutcome, PhoneMessages, PhoneMove, PhoneTasks, PhoneTerminals,
    PhoneTools, PhoneUploads, TaskStart, ToolCall, ToolRun, UnsavedWorkProbe, Work,
};
use crate::testing::{Log, MemoryDisk};

/// The options the original gives to git, with the names it has for them.
fn options_of(probe: &UnsavedWorkProbe) -> Value {
    let mut options = Map::from_iter([("nonInteractive".to_owned(), json!(true))]);
    if let Some(owner) = &probe.owner {
        options.insert(
            "owner".to_owned(),
            json!({ "id": owner.id, "branch": owner.branch }),
        );
    }
    if let Some(auto_cleanup) = probe.auto_cleanup {
        options.insert("autoCleanup".to_owned(), json!(auto_cleanup));
    }
    if let Some(pull_request) = &probe.pull_request {
        options.extend([
            ("prNumber".to_owned(), json!(pull_request.number)),
            ("prState".to_owned(), json!(pull_request.state)),
            ("prUrl".to_owned(), json!(pull_request.url)),
            ("prHeadShas".to_owned(), json!(pull_request.head_shas)),
        ]);
    }
    options.into()
}

impl World {
    fn begin(&self, what: &str, project_id: &str, task_id: &str) -> Work<TaskStart> {
        self.log.note(json!({ what: task_id, "of": project_id }));
        let (outcome, this) = (self.given(), self.this());
        async move {
            let outcome = StartSessionOutcome::from_wire(outcome.await?.as_str().unwrap()).unwrap();
            let is_starting = outcome == StartSessionOutcome::Starting;
            let settled =
                is_starting.then(|| this.given().map(|ended| ended.map(|_| ())).boxed_local());
            Ok(TaskStart { outcome, settled })
        }
        .boxed_local()
    }

    fn pending(&self, place: &str) -> Work<GitPendingChangesResult> {
        let pending = self.now_or_later(&["pending", place]);
        async {
            // The recording gives only what a move reads.
            let mut pending = pending.await?;
            pending["currentBranch"] = Value::Null;
            Ok(read(&pending))
        }
        .boxed_local()
    }
}

impl PhoneTasks for World {
    fn move_task(&self, asked: PhoneMove, on_committed: Box<dyn FnOnce()>) -> Work<()> {
        self.log.note(json!({
            "moves": asked.input, "as": "mobile", "of": asked.project_id, "in": asked.project_path,
        }));
        let moving = self.until_certain(on_committed);
        async { moving.await.map(|_| ()) }.boxed_local()
    }

    fn start(&self, project_id: &str, task_id: &str) -> Work<TaskStart> {
        self.begin("starts", project_id, task_id)
    }

    fn open(&self, project_id: &str, task_id: &str) -> Work<TaskStart> {
        self.begin("opens", project_id, task_id)
    }

    fn pause(
        &self,
        project_id: &str,
        task_id: &str,
        on_accepted: Box<dyn FnOnce()>,
    ) -> Work<PauseOutcome> {
        self.log
            .note(json!({ "pauses": task_id, "of": project_id }));
        let pausing = self.until_certain(on_accepted);
        async {
            Ok(match pausing.await?.as_str() {
                Some("not-live") => PauseOutcome::NotLive,
                Some("declined") => PauseOutcome::Declined,
                _ => PauseOutcome::Paused,
            })
        }
        .boxed_local()
    }

    fn unsaved_in_worktree(
        &self,
        worktree: &str,
        probe: UnsavedWorkProbe,
    ) -> Work<GitPendingChangesResult> {
        self.log
            .note(json!({ "looksIn": worktree, "options": options_of(&probe) }));
        self.pending(worktree)
    }

    fn unsaved_on_branch(
        &self,
        project_path: &str,
        branch: LocalBranch,
        probe: UnsavedWorkProbe,
    ) -> Work<GitPendingChangesResult> {
        let looks_at = json!({ "name": branch.name, "baseBranch": branch.base_branch });
        self.log.note(
            json!({ "looksAt": looks_at, "of": project_path, "options": options_of(&probe) }),
        );
        self.pending(&branch.name)
    }
}

impl PhoneMessages for World {
    fn hold(&self, message: MessageToHold) -> Asked<Held> {
        let mut holds = json!({
            "projectId": message.project_id, "taskId": message.task_id, "message": message.text,
        });
        if let Some(session_id) = message.sent_to_session {
            holds["sentToSession"] = session_id.into();
        }
        self.log.note(json!({ "holds": holds }));
        let refusal = or_gone(self.fact(&["holdRefusal"]))?;
        Ok(match refusal.as_str() {
            Some(error) => Held::Refused {
                error: error.to_owned(),
            },
            None => Held::Kept,
        })
    }

    fn submit(&self, session_id: &str, text: &str, leading_packets: Vec<String>) -> Work<()> {
        self.log.note(json!({
            "submits": text, "to": session_id, "after": with_slashes(leading_packets),
            "bracketed": true, "from": "mobile-bridge", "as": "person",
        }));
        let submitted = terminal_answer(self.fact(&["terminalFails"]) == true);
        async { Ok(submitted?) }.boxed_local()
    }
}

/// This computer may join a path with a backslash, which then has quotes round it. The recording never does.
fn with_slashes(packets: Vec<String>) -> Vec<String> {
    let plain = |packet: String| {
        if packet.contains('\\') {
            return packet.replace('\\', "/").replace('\'', "");
        }
        packet
    };
    packets.into_iter().map(plain).collect()
}

fn terminal_answer(fails: bool) -> Result<(), Caught> {
    if fails {
        return Err(Caught::named("TypeError", "the terminal is gone"));
    }
    Ok(())
}

/// The recording gives the code and the text of the original's error.
fn refusal(refused: &Value) -> CommandTerminalStartError {
    let text = refused[1].as_str().unwrap().to_owned();
    let error = match refused[0].as_str().unwrap() {
        "unknown-project" => CommandTerminalStartError::UnknownProject,
        "command-terminal-limit" => CommandTerminalStartError::Limit,
        "slot-taken" => CommandTerminalStartError::SlotTaken("slot-1".to_owned()),
        "spawn-failed" => CommandTerminalStartError::SpawnFailed(text.clone()),
        "conversation-gone" => CommandTerminalStartError::ConversationGone(text.clone().leak()),
        "conversation-open" => CommandTerminalStartError::ConversationOpen,
        code => panic!("no such refusal: {code}"),
    };
    assert_eq!(error.to_string(), text);
    error
}

impl PhoneTerminals for World {
    fn start(
        &self,
        project_id: &str,
        agent_session_id: Option<&str>,
    ) -> Work<SpawnTransientSessionResult> {
        let mut input = json!({ "projectId": project_id, "unattended": true });
        if let Some(agent_session_id) = agent_session_id {
            input["resumeAgentSessionId"] = agent_session_id.into();
        }
        self.log.note(json!({ "startsTerminal": input }));
        let outcome = self.given();
        async {
            let outcome = outcome.await?;
            if let Some(display_name) = outcome["missing"].as_str() {
                return Err(AgentCliNotFoundError::new("claude", display_name).into());
            }
            if let Some(refused) = outcome.get("refused") {
                return Err(refusal(refused).into());
            }
            Ok(read(&outcome))
        }
        .boxed_local()
    }

    fn earlier(&self, project_id: &str) -> Work<Vec<CommandTerminalHistoryEntry>> {
        // A script without any has an app that keeps no record yet.
        if !self.fact(&["earlier"]).is_null() {
            self.log.note(json!({ "earlierOf": project_id }));
        }
        let entries = self.list(&["earlier", project_id]);
        async { entries }.boxed_local()
    }
}

impl PhoneTools for World {
    fn open_project(&self) -> Option<String> {
        self.fact(&["openProject"]).as_str().map(str::to_owned)
    }

    fn of_project(&self, project_id: &str) -> Asked<Option<ToolRun>> {
        let Some(project) = self.get(project_id)? else {
            return Ok(None);
        };
        let this = self.this();
        let run = move |call: ToolCall| -> LocalBoxFuture<'static, Asked<CommandResponse>> {
            let attachments = call.attachments.iter().map(|staged| {
                let mut shown = json!({ "filePath": staged.file_path });
                let file = serde_json::to_value(&staged.file).unwrap();
                shown
                    .as_object_mut()
                    .unwrap()
                    .extend(file.as_object().unwrap().clone());
                shown
            });
            this.log.note(json!({
                "tool": call.tool, "params": call.params, "of": project.id, "byPhone": true,
                "attachments": attachments.collect::<Vec<_>>(),
            }));
            let answer = this.now_or_later(&["tools", &call.tool]);
            async {
                let answer = answer.await?;
                let text = |key: &str| answer[key].as_str().map(str::to_owned);
                Ok(CommandResponse {
                    success: answer["success"] == true,
                    data: answer.get("data").cloned(),
                    error: text("error"),
                    message: text("message"),
                    picture: None,
                })
            }
            .boxed_local()
        };
        Ok(Some(Box::new(run)))
    }
}

impl PasteSessions for Worker {
    fn permission_prompt_open(&self, session_id: &str) -> bool {
        let asking = self.fact("asking");
        asking
            .as_array()
            .is_some_and(|asking| asking.contains(&json!(session_id)))
    }

    fn bracketed_paste_mode(&self, session_id: &str) -> Option<bool> {
        self.fact("bracketed")[session_id].as_bool()
    }

    fn path_context(&self, _session_id: &str) -> Option<SessionPathContext> {
        Some(SessionPathContext {
            shell: "bash".to_owned(),
            cli_target: None,
        })
    }

    fn pasted_images(&self, _session_id: &str) -> Option<PastedImageCapability> {
        None
    }

    fn place_from_stored(&self, _target: &StoredCliTarget) -> Option<PastePlace> {
        None
    }

    fn path_in_wsl(&self, _local_path: &str, _target: &StoredCliTarget) -> String {
        panic!("no session here runs in WSL")
    }

    fn paste_content(&self, session_id: &str, packets: Vec<String>) -> Pasting {
        self.log.note(json!({
            "pastes": with_slashes(packets), "to": session_id, "bracketed": true, "from": "mobile-bridge",
        }));
        let pasted = terminal_answer(self.fact("terminalFails") == true);
        Box::pin(async { Ok(pasted?) })
    }
}

/// The ids the recorder makes: the last byte counts up.
#[derive(Default)]
struct CountedIds(AtomicU8);

impl RandomSource for CountedIds {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        bytes.fill(0);
        *bytes.last_mut().unwrap() = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(())
    }
}

/// The recorder's clock begins at a million.
struct RecordedDate(Arc<Log>);

impl Clock for RecordedDate {
    fn now(&self) -> i64 {
        i64::try_from(self.0.now()).unwrap() + 1_000_000
    }
}

/// Every project is on this computer, unless the script says that a copy to its host fails.
struct Hosts(Arc<Worker>);

impl ProjectHosts for Hosts {
    fn path_on_host(&self, _project_path: &Path, _local_path: &Path) -> Option<String> {
        let fails = self.0.fact("hostFails");
        fails.is_string().then(|| "/far/file".to_owned())
    }

    fn copy_to_host(&self, _project_path: &Path, _local_path: &Path) -> HostCopying {
        let reason = self.0.fact("hostFails").as_str().unwrap().to_owned();
        Box::pin(async { Ok(Some(reason)) })
    }
}

pub(super) fn uploads(
    log: &Arc<Log>,
    disk: &Arc<MemoryDisk>,
    sessions: Arc<Worker>,
    runtime: Handle,
) -> PhoneUploads {
    PhoneUploads {
        store: UploadStore::new(UploadStoreParts {
            files: disk.clone(),
            hosts: Arc::new(Hosts(Arc::clone(&sessions))),
            reports: log.clone(),
            random: Arc::new(CountedIds::default()),
            clock: Arc::new(RecordedDate(Arc::clone(log))),
            runtime,
        }),
        files: disk.clone(),
        sessions,
    }
}
