//! What the worker is asked to read, and when.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use kangentic_shared_content::retrieval::answer_agent::{CodeSweepPlan, code_sweep_plan};
use kangentic_shared_types::{KnowledgeGraphIndexCorpus, Project};

use super::schedule::Timer;
use super::{
    ArchiveSession, ArchiveSweep, BuildIndexesWhenQuiet, COMMAND_TERMINAL_INDEX_DEBOUNCE,
    CancelJob, ChangeStep, CodeStep, CodeSweepResult, CommitStep, CommitSweepResult,
    ConvertLegacyTranscripts, ConvertedTranscripts, FINALIZE_DEBOUNCE,
    IndexCommandTerminalConversation, IndexSession, IndexSweep, IndexSweepResult, IndexSweepSteps,
    Inner, LIVE_INDEX_DEBOUNCE, MigrateVecLayout, Purge, StorageUpkeep, TASK_RECORD_DEBOUNCE,
};
use crate::remote_targets::{RemoteTargets, collect_remote_targets};
use crate::store::connection::lock;
use crate::worker::calls::{CallError, CallTimeout, RetrievalRequest, call, notify};

const BYTES_PER_MB: f64 = 1024.0 * 1024.0;

impl Inner {
    fn remote_targets(&self) -> RemoteTargets {
        collect_remote_targets(&*self.parts.remote_agents)
    }

    /// A sweep nobody can stop.
    pub(super) async fn sweep_in_worker(
        &self,
        project_id: &str,
        steps: IndexSweepSteps,
    ) -> Result<IndexSweepResult, CallError> {
        let request = IndexSweep {
            project_id: project_id.to_owned(),
            job_id: None,
            steps,
            remote_targets: self.remote_targets(),
        };
        call(&*self.parts.calls, &request, CallTimeout::Never).await
    }

    /// Reads a session's conversation again, and once it has finished its subagents and its changes too.
    fn chain_index_session(
        self: &Arc<Self>,
        project_id: String,
        session_id: String,
        finished: bool,
    ) {
        let service = Arc::clone(self);
        self.chain(async move {
            let changes = finished.then(|| ChangeStep {
                project_path: service.project_path(&project_id),
            });
            let request = IndexSession {
                project_id,
                session_id,
                subagents: finished,
                changes,
                remote_targets: service.remote_targets(),
            };
            call(&*service.parts.calls, &request, CallTimeout::Never).await?;
            service.parts.embed_engine.mark_dirty(&request.project_id);
            Ok(())
        });
    }

    /// The project a session's conversation is indexed in. None for a session that has none.
    fn project_to_index_in(&self, session_id: &str) -> Option<String> {
        if self.is_disposed() || !self.is_indexing_enabled() {
            return None;
        }
        let sessions = &self.parts.sessions;
        if sessions
            .session(session_id)
            .is_some_and(|session| session.transient)
        {
            return None;
        }
        sessions
            .project_id_of(session_id)
            .filter(|project_id| !project_id.is_empty())
    }

    pub(super) fn schedule_finalize_index(self: &Arc<Self>, session_id: &str) {
        if !self.is_indexing_enabled() {
            return;
        }
        let session = session_id.to_owned();
        self.arm(
            Timer::Finalize,
            session_id,
            FINALIZE_DEBOUNCE,
            move |service| {
                let Some(project_id) = service.project_to_index_in(&session) else {
                    return;
                };
                let Some(settled) = service.parts.sessions.remote_transcript_settled(&session)
                else {
                    service.chain_index_session(project_id, session, true);
                    return;
                };
                // The last text of a session on a server is on its way. The other jobs do not wait for it.
                let waiting = Arc::clone(service);
                service.runtime.spawn(async move {
                    settled.await;
                    if !waiting.is_disposed() {
                        waiting.chain_index_session(project_id, session, true);
                    }
                });
            },
        );
    }

    pub(super) fn schedule_live_index(self: &Arc<Self>, session_id: &str) {
        if !self.is_indexing_enabled() {
            return;
        }
        let session = session_id.to_owned();
        self.arm(
            Timer::LiveIndex,
            session_id,
            LIVE_INDEX_DEBOUNCE,
            move |service| {
                if let Some(project_id) = service.project_to_index_in(&session) {
                    service.chain_index_session(project_id, session, false);
                }
            },
        );
    }

    /// The copy of a conversation is kept while indexing is off too. The project is asked for now, because the
    /// session may be gone later.
    pub(super) fn schedule_archive(self: &Arc<Self>, session_id: &str, delay: Duration) {
        let sessions = &self.parts.sessions;
        let is_a_tasks = sessions.session(session_id).is_none_or(|session| {
            !session.transient
                && session
                    .workflow_id
                    .as_deref()
                    .unwrap_or_default()
                    .is_empty()
        });
        if !is_a_tasks {
            return;
        }
        let project_id = sessions.project_id_of(session_id);
        let Some(project_id) = project_id.filter(|project_id| !project_id.is_empty()) else {
            return;
        };
        let session_id = session_id.to_owned();
        self.arm(Timer::Archive, &session_id.clone(), delay, move |service| {
            let archiving = Arc::clone(service);
            service.chain(async move {
                let request = ArchiveSession {
                    project_id,
                    session_id,
                    remote_targets: archiving.remote_targets(),
                };
                call(&*archiving.parts.calls, &request, CallTimeout::Never).await?;
                Ok(())
            });
        });
    }

    pub(super) fn schedule_command_terminal_index(
        self: &Arc<Self>,
        project_id: &str,
        agent_session_id: &str,
    ) {
        if !self.is_indexing_enabled() {
            return;
        }
        let project_id = project_id.to_owned();
        let conversation = agent_session_id.to_owned();
        self.arm(
            Timer::CommandTerminal,
            agent_session_id,
            COMMAND_TERMINAL_INDEX_DEBOUNCE,
            move |service| {
                if !service.is_indexing_enabled() {
                    return;
                }
                let indexing = Arc::clone(service);
                service.chain(async move {
                    let request = IndexCommandTerminalConversation {
                        project_id,
                        agent_session_id: conversation,
                        remote_targets: indexing.remote_targets(),
                    };
                    call(&*indexing.parts.calls, &request, CallTimeout::Never).await?;
                    Ok(())
                });
            },
        );
    }

    /// A board changed. A drag, or many edits of an agent, settle into one sweep.
    pub(super) fn schedule_task_record_sweep(self: &Arc<Self>, project_id: &str) {
        let project = project_id.to_owned();
        self.arm(
            Timer::TaskRecords,
            project_id,
            TASK_RECORD_DEBOUNCE,
            move |service| {
                service.queue_record_sweeps(&project);
                service.summary_scheduler.request(&project);
            },
        );
    }

    /// Whether a sweep of the project that is being opened still has a point.
    fn is_sweeping(&self, project_id: &str) -> bool {
        let is_active = {
            let state = lock(&self.state);
            !state.disposed && state.active_sweep_project_id.as_deref() == Some(project_id)
        };
        is_active && self.is_open(project_id)
    }

    /// Names a sweep that can be stopped from here on. None when the project was left meanwhile. The request is
    /// made before, because the app may leave the project while it is asked for the parts of one.
    fn begin_sweep(&self, project_id: &str, kind: &str) -> Option<String> {
        if !self.is_open(project_id) {
            return None;
        }
        let mut state = lock(&self.state);
        if state.disposed || state.active_sweep_project_id.as_deref() != Some(project_id) {
            return None;
        }
        let job_id = format!("{kind}-{}", state.next_job());
        state.active_sweep_job_id = Some(job_id.clone());
        Some(job_id)
    }

    /// Sends a sweep that [`Self::begin_sweep`] named. The worker forgets a cancel for a job it has not got yet,
    /// so one that was stopped just before it was sent is cancelled again.
    fn send_sweep<Request: RetrievalRequest>(
        &self,
        request: &Request,
        job_id: &str,
    ) -> impl Future<Output = Result<Request::Answer, CallError>> + use<Request> {
        let swept = call(&*self.parts.calls, request, CallTimeout::Never);
        if lock(&self.state).active_sweep_job_id.as_deref() != Some(job_id) {
            self.cancel_job(Some(job_id.to_owned()));
        }
        swept
    }

    fn end_sweep(&self, job_id: &str) {
        let mut state = lock(&self.state);
        if state.active_sweep_job_id.as_deref() == Some(job_id) {
            state.active_sweep_job_id = None;
        }
    }

    pub(super) fn cancel_job(&self, job_id: Option<String>) {
        if let Some(job_id) = job_id {
            notify(&*self.parts.calls, &CancelJob { job_id });
        }
    }

    pub(super) fn cancel_active_sweep(&self) {
        let cancelled = lock(&self.state).active_sweep_job_id.take();
        self.cancel_job(cancelled);
    }

    fn schedule_archive_sweep(self: &Arc<Self>, project_id: String) {
        let service = Arc::clone(self);
        self.chain(async move {
            if !service.is_sweeping(&project_id) {
                return Ok(());
            }
            let remote_targets = service.remote_targets();
            let Some(job_id) = service.begin_sweep(&project_id, "archive") else {
                return Ok(());
            };
            let request = ArchiveSweep {
                project_id,
                job_id: job_id.clone(),
                remote_targets,
            };
            let swept = service.send_sweep(&request, &job_id).await;
            service.end_sweep(&job_id);
            let swept = swept?;
            if swept.archived > 0 || swept.purged > 0 {
                let (archived, purged) = (swept.archived, swept.purged);
                tracing::info!("[retrieval] archived {archived} conversations, purged {purged}");
            }
            Ok(())
        });
    }

    pub(super) fn start_for_project(self: &Arc<Self>, project: &Project) {
        if self.is_disposed() {
            return;
        }
        self.attach();
        let left = {
            let mut state = lock(&self.state);
            let before = state.active_sweep_project_id.replace(project.id.clone());
            let is_another = before.as_ref() != Some(&project.id);
            is_another
                .then(|| state.active_sweep_job_id.take())
                .flatten()
        };
        self.cancel_job(left);
        let service = Arc::clone(self);
        let project = project.clone();
        // Later, so that opening a project does not wait for it.
        self.runtime.spawn(async move {
            if !service.is_disposed() && service.is_open(&project.id) {
                service.sweep_opened_project(project);
            }
        });
    }

    fn sweep_opened_project(self: &Arc<Self>, project: Project) {
        let project_id = project.id.clone();
        if !self.is_indexing_enabled() {
            // The original queues the archive sweep first, but no job of its chain starts before this returns.
            // Here one may, on another thread, and the conversion has to reach the worker before it.
            self.upgrade_project_storage(&project.id);
            self.schedule_archive_sweep(project_id);
            return;
        }
        if self.is_semantic_enabled() {
            self.ensure_model_download(true);
        }
        let service = Arc::clone(self);
        self.chain(async move {
            if !service.is_sweeping(&project.id) {
                return Ok(());
            }
            let steps = IndexSweepSteps {
                reconcile_vec: true,
                purge: Some(Purge::Chunks),
                conversations: true,
                command_terminals: true,
                tasks: true,
                changes: Some(ChangeStep {
                    project_path: Some(project.path.clone()),
                }),
                commits: service.commit_step(Some(&project.path)),
                code: Some(service.code_step(Some(&project.path))),
            };
            let remote_targets = service.remote_targets();
            let Some(job_id) = service.begin_sweep(&project.id, "open") else {
                return Ok(());
            };
            let request = IndexSweep {
                project_id: project.id.clone(),
                job_id: Some(job_id.clone()),
                steps,
                remote_targets,
            };
            let result = service.send_sweep(&request, &job_id).await?;
            service.end_sweep(&job_id);
            service.after_sweep(&project.id, &result);
            if !service.is_disposed() && service.is_open(&project.id) {
                service.upgrade_project_storage(&project.id);
            }
            service.parts.embed_engine.mark_dirty(&project.id);
            service.summary_scheduler.request(&project.id);
            Ok(())
        });
        self.schedule_archive_sweep(project_id);
    }

    fn base_branch_of(&self, project_path: &str) -> String {
        (self.parts.base_branch)(project_path).unwrap_or_else(|_| "main".to_owned())
    }

    pub(super) fn commit_step(&self, project_path: Option<&str>) -> Option<CommitStep> {
        let project_path = project_path.filter(|path| !path.is_empty())?;
        Some(CommitStep {
            project_path: project_path.to_owned(),
            base_branch: self.base_branch_of(project_path),
            allow_full_read: self.may_read_whole_branches(),
        })
    }

    pub(super) fn code_plan(&self) -> CodeSweepPlan {
        let mut config = self.config();
        if let Some(config) = config
            .as_mut()
            .filter(|_| !self.parts.embedding_models.is_supported())
        {
            config.enabled = Some(false);
        }
        code_sweep_plan::<Infallible>(Ok(config.as_ref()))
    }

    fn code_step(&self, project_path: Option<&str>) -> CodeStep {
        let plan = self.code_plan();
        let read_from =
            project_path.filter(|path| plan == CodeSweepPlan::Index && !path.is_empty());
        CodeStep {
            plan,
            project_path: project_path.map(str::to_owned),
            base_branch: read_from
                .map_or_else(|| "main".to_owned(), |path| self.base_branch_of(path)),
            allow_full_read: self.may_read_whole_branches(),
        }
    }

    pub(super) fn code_branch_size(
        &self,
        project_id: &str,
        project_path: &str,
    ) -> super::BranchReading {
        let base_branch = self.base_branch_of(project_path);
        self.parts
            .code_status
            .branch_size(project_id, project_path, &base_branch)
    }

    /// A branch that could not be read whole yet is read once that is allowed.
    pub(super) fn after_sweep(self: &Arc<Self>, project_id: &str, result: &IndexSweepResult) {
        let commits = result.commits.is_some_and(|commits| commits.deferred);
        let code = result.code.is_some_and(|code| code.deferred);
        if commits || code {
            let project = project_id.to_owned();
            self.arm_once(
                Timer::DeferredBranch,
                project_id,
                self.until_branch_full_reads(),
                move |service| service.queue_record_sweeps(&project),
            );
        }
    }

    /// Reads the tasks, the changes, the commits and the source code again.
    pub(super) fn queue_record_sweeps(self: &Arc<Self>, project_id: &str) {
        if self.is_disposed() || !self.is_indexing_enabled() {
            return;
        }
        let service = Arc::clone(self);
        let project_id = project_id.to_owned();
        self.chain(async move {
            if !service.project_still_exists(&project_id) {
                return Ok(());
            }
            let project_path = service.project_path(&project_id);
            let steps = IndexSweepSteps {
                purge: Some(Purge::State),
                tasks: true,
                commits: service.commit_step(project_path.as_deref()),
                code: Some(service.code_step(project_path.as_deref())),
                changes: Some(ChangeStep { project_path }),
                ..IndexSweepSteps::default()
            };
            let result = service.sweep_in_worker(&project_id, steps).await?;
            service.after_sweep(&project_id, &result);
            let tasks = result.tasks.unwrap_or_default();
            let changes = result.changes.unwrap_or_default();
            let CommitSweepResult {
                indexed: commits_indexed,
                removed: commits_removed,
                relinked,
                ..
            } = result.commits.unwrap_or_default();
            let CodeSweepResult {
                indexed: code_indexed,
                removed: code_removed,
                ..
            } = result.code.unwrap_or_default();
            let has_new_text =
                tasks.indexed > 0 || tasks.removed > 0 || changes.indexed > 0 || code_indexed > 0;
            if has_new_text {
                service.parts.embed_engine.mark_dirty(&project_id);
            }
            if has_new_text
                || result.purged > 0
                || commits_indexed > 0
                || commits_removed > 0
                || relinked > 0
                || code_removed > 0
            {
                service.parts.graph.notify_changed(&project_id);
            }
            Ok(())
        });
    }

    /// Code alone waits in vain while the source code is not indexed.
    pub(super) fn is_worth_draining(&self, waiting: &[KnowledgeGraphIndexCorpus]) -> bool {
        waiting.iter().any(|corpus| {
            *corpus != KnowledgeGraphIndexCorpus::Code || self.code_plan() == CodeSweepPlan::Index
        })
    }

    /// Stops the upkeep of this project, or of any. A project that is deleted must not be asked about again.
    pub(super) fn cancel_storage_upkeep(&self, project_id: Option<&str>) {
        let cancelled = lock(&self.state)
            .storage_upkeep
            .take_if(|upkeep| project_id.is_none_or(|project_id| upkeep.project_id == project_id));
        self.cancel_job(cancelled.map(|upkeep| upkeep.job_id));
    }

    /// Sends a step of an upkeep. As with a sweep, one that was stopped just before is cancelled again.
    fn send_upkeep_step<Request: RetrievalRequest>(
        &self,
        run: u64,
        request: &Request,
        job_id: String,
    ) -> impl Future<Output = Result<Request::Answer, CallError>> + use<Request> {
        let done = call(&*self.parts.calls, request, CallTimeout::Never);
        let runs_on = lock(&self.state)
            .storage_upkeep
            .as_ref()
            .is_some_and(|upkeep| upkeep.run == run);
        if !runs_on {
            self.cancel_job(Some(job_id));
        }
        done
    }

    /// Names the next step of an upkeep. None once the upkeep was stopped.
    fn next_upkeep_step(&self, run: u64) -> Option<String> {
        let mut state = lock(&self.state);
        if state.storage_upkeep.as_ref()?.run != run {
            return None;
        }
        let job_id = format!("upkeep-{}", state.next_job());
        state.storage_upkeep.as_mut()?.job_id.clone_from(&job_id);
        Some(job_id)
    }

    /// Brings what an older release stored into today's form. It does not wait in the chain, because it can
    /// take minutes. The next open goes on where it stopped.
    fn upgrade_project_storage(self: &Arc<Self>, project_id: &str) {
        let mut other_project_ids = self.registered_project_ids();
        other_project_ids.retain(|id| id != project_id);
        let (run, job_id, replaced) = {
            let mut state = lock(&self.state);
            let running = state.storage_upkeep.as_ref();
            if running.is_some_and(|upkeep| upkeep.project_id == project_id) {
                return;
            }
            let run = state.next_job();
            let job_id = format!("upkeep-{run}");
            let replaced = state.storage_upkeep.replace(StorageUpkeep {
                run,
                project_id: project_id.to_owned(),
                job_id: job_id.clone(),
            });
            (run, job_id, replaced)
        };
        self.cancel_job(replaced.map(|upkeep| upkeep.job_id));
        let first = ConvertLegacyTranscripts {
            project_id: project_id.to_owned(),
            other_project_ids,
            job_id: job_id.clone(),
        };
        // Sent here and not in the task, so that it arrives before the archive sweep that comes next.
        let converted = self.send_upkeep_step(run, &first, job_id);
        let service = Arc::clone(self);
        self.runtime.spawn(async move {
            if let Err(error) = service
                .run_storage_upkeep(run, first.project_id, converted)
                .await
            {
                tracing::warn!("[retrieval] storage upkeep stopped: {error}");
            }
            lock(&service.state)
                .storage_upkeep
                .take_if(|upkeep| upkeep.run == run);
        });
    }

    async fn run_storage_upkeep(
        &self,
        run: u64,
        project_id: String,
        converted: impl Future<Output = Result<ConvertedTranscripts, CallError>>,
    ) -> Result<(), CallError> {
        let converted = converted.await?;
        if converted.converted > 0 {
            let megabytes = (converted.bytes.get() / BYTES_PER_MB).round();
            let (count, moved) = (converted.converted, converted.moved);
            tracing::info!(
                "[retrieval] converted {count} legacy transcripts ({megabytes} MB), {moved} moved to their own project"
            );
        }
        let Some(job_id) = self.next_upkeep_step(run) else {
            return Ok(());
        };
        let layout = MigrateVecLayout {
            project_id: project_id.clone(),
            job_id: job_id.clone(),
        };
        self.send_upkeep_step(run, &layout, job_id).await?;
        let Some(job_id) = self.next_upkeep_step(run) else {
            return Ok(());
        };
        let indexes = BuildIndexesWhenQuiet {
            project_id,
            job_id: job_id.clone(),
        };
        self.send_upkeep_step(run, &indexes, job_id).await?;
        Ok(())
    }
}
