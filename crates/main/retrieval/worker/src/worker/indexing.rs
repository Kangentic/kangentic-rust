//! The reads that fill the index and the archive (`index-methods.ts`, `archive-methods.ts`).

use std::sync::Arc;

use kangentic_retrieval_embedder::change::ChangeReader;
use kangentic_retrieval_embedder::sweep::Sweeps;
use kangentic_retrieval_index::remote_targets::{RemoteTargets, adopt_remote_targets};
use kangentic_retrieval_index::retrieval_service::{
    ArchiveSession, ArchiveSweep, ArchiveSweepResult, CodeStep, CodeSweepResult,
    IndexCommandTerminalConversation, IndexSession, IndexSweep, IndexSweepResult, Purge,
};
use kangentic_retrieval_index::store::connection::IndexDatabase;
use kangentic_retrieval_index::store::reconcile_vec_orphans;
use kangentic_retrieval_index::store::vec::has_vec_support;
use kangentic_retrieval_index::store::write_budget::await_write_turn;
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_shared_content::retrieval::answer_agent::CodeSweepPlan;
use serde_json::{Value, json};

use super::methods::{Answered, HostDatabases, Worker, WorkerHost, answer};
use super::requests::RecordOffTaskAgentTurns;
use crate::archive::TranscriptArchive;
use crate::conversation::indexer::{ConversationIndexer, INDEX_WINDOW_BYTES};
use crate::error::WorkerError;

fn count(count: usize) -> u64 {
    count as u64
}

impl<Host: WorkerHost> Worker<Host> {
    fn indexer(&self) -> ConversationIndexer<Host> {
        let tools = &self.tools;
        ConversationIndexer {
            databases: Arc::clone(&self.host),
            agents: tools.agents.clone(),
            files: Arc::clone(&tools.archive_files),
            stamps: Arc::clone(&tools.stamps),
            clock: Arc::clone(&tools.clock),
            timer: Arc::clone(&tools.timer),
            window_bytes: INDEX_WINDOW_BYTES,
        }
    }

    fn archive(&self) -> TranscriptArchive<HostDatabases<'_, Host>> {
        let tools = &self.tools;
        TranscriptArchive {
            databases: HostDatabases(&self.host),
            agents: tools.agents.clone(),
            files: Arc::clone(&tools.archive_files),
            window_bytes: INDEX_WINDOW_BYTES,
            stamps: tools.stamps.clone(),
            clock: Arc::clone(&tools.clock),
            reader: self.archive.clone(),
        }
    }

    fn sweeps(&self) -> Sweeps<HostDatabases<'_, Host>> {
        let tools = &self.tools;
        Sweeps {
            projects: HostDatabases(&self.host),
            stamps: Arc::clone(&tools.stamps),
            clock: Arc::clone(&tools.clock),
            timer: Arc::clone(&tools.timer),
            zone: tools.zone.clone(),
        }
    }

    /// Which tools of an agent change files.
    fn change_reader(&self) -> ChangeReader {
        let agents = self.tools.agents.clone();
        ChangeReader {
            tools_for: Arc::new(move |session_type| {
                let adapter = agents.of_session(session_type);
                adapter.map_or_else(Vec::new, |adapter| {
                    adapter.facts().file_change_tools.clone()
                })
            }),
            platform: self.tools.platform,
        }
    }

    fn adopt(&self, targets: RemoteTargets) {
        adopt_remote_targets(&self.tools.agents, targets);
    }

    /// Answers the methods that read conversations into the project's database.
    pub(super) async fn indexing(&self, method: &str, params: Value) -> Answered {
        match method {
            IndexSession::METHOD => {
                answer(params, async |request: IndexSession| {
                    self.adopt(request.remote_targets);
                    let (project_id, session_id) = (&request.project_id, &request.session_id);
                    let indexer = self.indexer();
                    let outcome = indexer.index_session(project_id, session_id).await?;
                    if request.subagents {
                        indexer.index_subagent_usage(project_id, session_id).await?;
                    }
                    let mut changes_indexed = 0;
                    if let Some(changes) = &request.changes {
                        let (path, reader) =
                            (changes.project_path.as_deref(), self.change_reader());
                        changes_indexed = self
                            .sweeps()
                            .sweep_change_records(project_id, path, &reader, || true)
                            .await
                            .indexed;
                    }
                    Ok(json!({ "outcome": outcome, "changesIndexed": changes_indexed }))
                })
                .await
            }
            RecordOffTaskAgentTurns::METHOD => {
                answer(params, async |request: RecordOffTaskAgentTurns| {
                    self.adopt(request.remote_targets);
                    let indexer = self.indexer();
                    let outcome = indexer
                        .record_off_task_agent_turns(&request.project_id, &request.run)
                        .await;
                    Ok(json!({ "outcome": outcome }))
                })
                .await
            }
            IndexCommandTerminalConversation::METHOD => {
                answer(params, async |request: IndexCommandTerminalConversation| {
                    self.adopt(request.remote_targets);
                    let outcome = self
                        .indexer()
                        .index_command_terminal_conversation(
                            &request.project_id,
                            &request.agent_session_id,
                        )
                        .await;
                    Ok(json!({ "outcome": outcome }))
                })
                .await
            }
            IndexSweep::METHOD => {
                answer(params, async |request: IndexSweep| {
                    let job = self.jobs.begin(request.job_id.as_deref());
                    let project_id = request.project_id.clone();
                    let should_continue = self.may_go_on(&project_id, &job);
                    self.sweep(request, &should_continue).await
                })
                .await
            }
            ArchiveSession::METHOD => {
                answer(params, async |request: ArchiveSession| {
                    self.adopt(request.remote_targets);
                    let archive = self.archive();
                    let outcome = archive
                        .archive_session(&request.project_id, &request.session_id)
                        .await?;
                    Ok(json!({ "outcome": outcome.as_str() }))
                })
                .await
            }
            _ => {
                answer(params, async |request: ArchiveSweep| {
                    let job = self.jobs.begin(Some(&request.job_id));
                    let should_continue = self.may_go_on(&request.project_id, &job);
                    self.adopt(request.remote_targets);
                    let swept = self
                        .archive()
                        .sweep(&request.project_id, &should_continue)
                        .await?;
                    Ok(ArchiveSweepResult {
                        archived: count(swept.archived),
                        purged: count(swept.purged),
                    })
                })
                .await
            }
        }
    }

    /// `index.sweep`: its steps, one after the other, until it has to stop.
    async fn sweep(
        &self,
        request: IndexSweep,
        should_continue: &(impl Fn() -> bool + Send + Sync),
    ) -> Result<IndexSweepResult, WorkerError> {
        let mut result = IndexSweepResult::default();
        let (project_id, steps) = (&request.project_id, request.steps);
        if steps.conversations || steps.command_terminals {
            self.adopt(request.remote_targets);
        }
        let (indexer, sweeps) = (self.indexer(), self.sweeps());
        if steps.reconcile_vec
            && let Some(database) = self.host.open(project_id)
            && database
                .with(|connection| Ok(has_vec_support(connection)))
                .unwrap_or_default()
        {
            let await_turn = || await_write_turn(&database, &*self.tools.clock);
            // The next sweep does what this one could not.
            let _ = reconcile_vec_orphans(&database, await_turn, should_continue).await;
        }
        if let Some(purge) = steps.purge
            && should_continue()
        {
            let from_chunks = purge == Purge::Chunks;
            let purged = indexer
                .purge_deleted_sessions(project_id, should_continue, from_chunks)
                .await;
            result.purged = count(purged);
        }
        if steps.conversations && should_continue() {
            indexer.sweep_project(project_id, should_continue).await?;
        }
        if steps.command_terminals && should_continue() {
            indexer
                .sweep_command_terminal_conversations(project_id, should_continue)
                .await;
        }
        if steps.tasks && should_continue() {
            result.tasks = Some(
                sweeps
                    .sweep_task_records(project_id, should_continue)
                    .await?,
            );
        }
        if let Some(changes) = &steps.changes
            && should_continue()
        {
            let (path, reader) = (changes.project_path.as_deref(), self.change_reader());
            let swept = sweeps.sweep_change_records(project_id, path, &reader, should_continue);
            result.changes = Some(swept.await);
        }
        if let Some(commits) = &steps.commits
            && should_continue()
        {
            let swept = sweeps.sweep_commit_records(
                self.host.branch(),
                project_id,
                Some(&commits.project_path),
                &commits.base_branch,
                commits.allow_full_read,
                should_continue,
            );
            result.commits = Some(swept.await?);
        }
        if let Some(code) = &steps.code
            && should_continue()
        {
            result.code = Some(
                self.sweep_code(&sweeps, project_id, code, should_continue)
                    .await?,
            );
        }
        Ok(result)
    }

    async fn sweep_code(
        &self,
        sweeps: &Sweeps<HostDatabases<'_, Host>>,
        project_id: &str,
        code: &CodeStep,
        should_continue: &(impl Fn() -> bool + Send + Sync),
    ) -> Result<CodeSweepResult, WorkerError> {
        match code.plan {
            CodeSweepPlan::Clear => {
                let is_cleared = sweeps.purge_code_records(project_id, should_continue).await;
                Ok(CodeSweepResult {
                    removed: u64::from(is_cleared),
                    ..CodeSweepResult::default()
                })
            }
            CodeSweepPlan::Keep => Ok(CodeSweepResult::default()),
            _ => {
                let swept = sweeps.sweep_code_records(
                    self.host.branch(),
                    project_id,
                    code.project_path.as_deref(),
                    &code.base_branch,
                    code.allow_full_read,
                    should_continue,
                );
                Ok(swept.await?)
            }
        }
    }
}
