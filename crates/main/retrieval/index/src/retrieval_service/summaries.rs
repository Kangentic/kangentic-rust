//! Who writes the summaries of the finished tasks, and what the map says about them.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectoryError;
use kangentic_config::outside::Later;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::retrieval::answer_agent::{AgentJob, task_summaries_on};
use kangentic_shared_content::retrieval::index_summary::SummaryActivity;
use kangentic_shared_types::{
    BackgroundCallJob, KnowledgeGraphSummaryCountsState, Number, SummaryChoice,
};
use tokio::sync::oneshot;

use super::schedule::Timer;
use super::{
    BackgroundCall, ChangeStep, IndexSweepSteps, Inner, ReadSummaryFingerprint, RebuildError,
    SUMMARY_PUSH_DEBOUNCE, SummaryWork, SummaryWriter,
};
use crate::answer::answer_run::{AnswerRun, AnswerRunError, AnswerRunFor, OnUsage};
use crate::app::{Caught, path_exists};
use crate::store::connection::lock;
use crate::worker::calls::{CallError, CallTimeout, call};

/// What a map's line about the summaries changes on. The time of the next try is not in it.
pub(super) type ActivityKey = (KnowledgeGraphSummaryCountsState, Number);

const fn key_of(activity: &SummaryActivity) -> ActivityKey {
    (activity.state, activity.skipped)
}

#[derive(Default)]
pub(super) struct Summaries {
    /// What a summary would be written with now.
    choice: Option<SummaryChoice>,
    /// The search for it runs.
    is_refreshing: bool,
    /// A refresh counts only while no newer one was started.
    generation: u64,
    /// What a refresh last found for each project. A change of the settings is compared with it.
    resolved: HashMap<String, SummaryChoice>,
    refresh_found_writer: bool,
}

fn choice_of(run: &AnswerRun) -> SummaryChoice {
    SummaryChoice {
        agent: run.agent.name().to_owned(),
        model: run.model.clone(),
        effort: run.effort.clone(),
    }
}

/// Why a summary was not written.
enum WriteError {
    Directory(AnswerDirectoryError),
    Agent(Caught),
}

impl From<AnswerDirectoryError> for WriteError {
    fn from(error: AnswerDirectoryError) -> Self {
        Self::Directory(error)
    }
}

fn caught(message: String) -> Caught {
    Box::new(CaughtError {
        name: Some("Error".to_owned()),
        message,
        ..CaughtError::default()
    })
}

impl From<WriteError> for Caught {
    fn from(error: WriteError) -> Self {
        match error {
            WriteError::Directory(error) => caught(error.to_string()),
            WriteError::Agent(error) => error,
        }
    }
}

/// What the service does for the scheduler. A service that is gone does nothing.
pub(super) struct Work(pub(super) Weak<Inner>);

impl SummaryWork for Work {
    fn is_enabled(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|service| service.summaries_enabled())
    }

    fn read_fingerprint(&self, project_id: &str) -> Later<Result<Option<String>, CallError>> {
        let service = self.0.upgrade();
        let project_id = project_id.to_owned();
        Box::pin(async move {
            let Some(service) = service.filter(|service| service.project_still_exists(&project_id))
            else {
                return Ok(None);
            };
            let request = ReadSummaryFingerprint { project_id };
            call(&*service.parts.calls, &request, CallTimeout::Never).await
        })
    }

    fn resolve_writer(&self, project_id: &str) -> Later<Result<Option<SummaryWriter>, Caught>> {
        let service = self.0.upgrade();
        let project_id = project_id.to_owned();
        Box::pin(async move {
            let Some(service) = service.filter(|service| service.project_still_exists(&project_id))
            else {
                return Ok(None);
            };
            let resolved = service.resolve_summary_run(&project_id).await;
            let run = resolved.map_err(|error| caught(error.to_string()))?;
            lock(&service.state).summaries.choice = run.as_ref().map(choice_of);
            Ok(run.map(|run| service.writer(project_id, run)))
        })
    }

    fn before_pass(&self, project_id: &str) -> Later<Result<(), CallError>> {
        let service = self.0.upgrade();
        let project_id = project_id.to_owned();
        Box::pin(async move {
            match service {
                Some(service) => service.before_summary_pass(project_id).await,
                None => Ok(()),
            }
        })
    }

    fn on_written(&self, project_id: &str, caught_up: bool) {
        if let Some(service) = self.0.upgrade() {
            // Sent before the sweep, which may start on another thread as soon as it is queued.
            service
                .parts
                .graph
                .request_region_names(project_id, caught_up);
            service.queue_record_sweeps(project_id);
        }
    }

    fn on_status_changed(&self, project_id: &str) {
        if let Some(service) = self.0.upgrade() {
            service.push_summary_activity(project_id);
        }
    }
}

impl Inner {
    pub(super) fn summaries_enabled(&self) -> bool {
        self.parts.embedding_models.is_supported()
            && self.config().is_some_and(|config| {
                config.indexing_enabled != Some(false)
                    && config.enabled == Some(true)
                    && task_summaries_on(Some(&config))
            })
    }

    /// How the summaries of a project are written. None when Settings or the CLI misses something.
    async fn resolve_summary_run(
        &self,
        project_id: &str,
    ) -> Result<Option<AnswerRun>, AnswerRunError> {
        let wanted = AnswerRunFor {
            home_project_id: project_id,
            chat_id: "summary",
            with_search: false,
            job: AgentJob::Summary,
        };
        let resolved = self.parts.answer_runs.resolve(wanted).await?;
        Ok(resolved.ok())
    }

    fn writer(&self, project_id: String, run: AnswerRun) -> SummaryWriter {
        let SummaryChoice {
            agent,
            model,
            effort,
        } = choice_of(&run);
        let call = BackgroundCall {
            project_id,
            job: BackgroundCallJob::TaskSummary,
            task_id: None,
            swimlane_id: None,
            agent: agent.clone(),
            requested_model: model.clone(),
            effort: effort.clone(),
        };
        let record_call = Arc::clone(&self.parts.record_call);
        let directories = Arc::clone(&self.parts.answer_runs.directories);
        let write = move |prompt: String| {
            let run = run.clone();
            let directories = Arc::clone(&directories);
            let ask = move |on_usage: OnUsage| -> Later<Result<String, Caught>> {
                Box::pin(async move {
                    let answer = directories
                        .with_answer_run_directory(|run_directory| async move {
                            let mut request = run.request(prompt, run_directory);
                            request.on_usage = Some(on_usage);
                            let answer = run.agent.answer_from_context(request);
                            answer.await.map_err(WriteError::Agent)
                        })
                        .await;
                    answer.map_err(Caught::from)
                })
            };
            record_call(call.clone(), Box::new(ask))
        };
        SummaryWriter {
            agent,
            model,
            effort,
            write: Arc::new(write),
        }
    }

    /// The changes and the commits of the tasks are read first, so that a summary is written with them.
    async fn before_summary_pass(self: Arc<Self>, project_id: String) -> Result<(), CallError> {
        let project_path = self.project_path(&project_id);
        let changes = IndexSweepSteps {
            changes: Some(ChangeStep {
                project_path: project_path.clone(),
            }),
            ..IndexSweepSteps::default()
        };
        let service = Arc::clone(&self);
        let project = project_id.clone();
        self.on_chain(async move { service.sweep_in_worker(&project, changes).await })
            .await?;
        tokio::time::sleep(self.until_branch_full_reads()).await;
        let service = Arc::clone(&self);
        self.on_chain(async move {
            let commits = IndexSweepSteps {
                commits: service.commit_step(project_path.as_deref()),
                ..IndexSweepSteps::default()
            };
            let result = service.sweep_in_worker(&project_id, commits).await?;
            service.after_sweep(&project_id, &result);
            Ok(())
        })
        .await
    }

    /// Who a rebuild has write the summaries again. None leaves them as they are.
    pub(super) async fn resolve_rewrite_choice(
        &self,
    ) -> Result<Option<SummaryChoice>, RebuildError> {
        if self.is_disposed() || !self.summaries_enabled() {
            return Ok(None);
        }
        let home = match self.open_project_id() {
            Some(open) => Some(open),
            None => self.first_project_id()?,
        };
        let Some(home) = home.filter(|home| !home.is_empty()) else {
            return Ok(None);
        };
        let Ok(Some(run)) = self.resolve_summary_run(&home).await else {
            return Ok(None);
        };
        let choice = choice_of(&run);
        lock(&self.state).summaries.choice = Some(choice.clone());
        Ok(Some(choice))
    }

    fn first_project_id(&self) -> Result<Option<String>, RebuildError> {
        let projects = self.parts.projects.list().map_err(RebuildError::Projects)?;
        Ok(projects.into_iter().next().map(|project| project.id))
    }

    /// Finds out again what a summary would be written with. `force` starts over, because the search that runs now
    /// has read older settings.
    ///
    /// Answers with what the search found once that was taken over. None when none was started, and an answer
    /// that never comes when a newer one took its place.
    fn refresh_summary_choice(
        self: &Arc<Self>,
        force: bool,
    ) -> Option<oneshot::Receiver<Option<SummaryChoice>>> {
        let (generation, project_id) = loop {
            let seen = lock(&self.state).summaries.generation;
            let project_id = self.open_project_id().filter(|id| !id.is_empty());
            let enabled = self.summaries_enabled();
            let mut state = lock(&self.state);
            if state.disposed || (state.summaries.is_refreshing && !force) {
                return None;
            }
            let summaries = &mut state.summaries;
            if summaries.generation != seen {
                // Another began meanwhile, maybe with newer settings than were read here.
                continue;
            }
            summaries.generation += 1;
            let Some(project_id) = project_id.filter(|_| enabled) else {
                summaries.choice = None;
                summaries.is_refreshing = false;
                if !enabled {
                    summaries.refresh_found_writer = false;
                }
                return None;
            };
            summaries.is_refreshing = true;
            break (summaries.generation, project_id);
        };
        let (refreshed, found) = oneshot::channel();
        let service = Arc::clone(self);
        self.runtime.spawn(async move {
            let resolved = service.resolve_summary_run(&project_id).await;
            let choice = resolved.ok().flatten().as_ref().map(choice_of);
            if service
                .take_refreshed_choice(generation, project_id, choice.clone())
                .await
            {
                // Only a change of the settings waits for it.
                let _ = refreshed.send(choice);
            }
        });
        Some(found)
    }

    /// False when a newer refresh took its place.
    async fn take_refreshed_choice(
        self: &Arc<Self>,
        generation: u64,
        project_id: String,
        choice: Option<SummaryChoice>,
    ) -> bool {
        let newly_found = {
            let mut state = lock(&self.state);
            let summaries = &mut state.summaries;
            if generation != summaries.generation {
                return false;
            }
            let found = choice.is_some();
            if let Some(choice) = &choice {
                summaries.resolved.insert(project_id, choice.clone());
            }
            summaries.choice = choice;
            summaries.is_refreshing = false;
            let found_before = std::mem::replace(&mut summaries.refresh_found_writer, found);
            found && !found_before
        };
        // Every pass before this one found no writer. Before the launch's own request, that one covers all.
        if newly_found && self.may_read_whole_branches() {
            self.request_every_project().await;
        }
        true
    }

    pub(super) fn reconcile_embed_worker(self: &Arc<Self>) {
        self.parts.embed_engine.reconcile();
        let project_id = self.open_project_id();
        let previous = {
            let mut state = lock(&self.state);
            state.summaries.choice = None;
            let resolved = &state.summaries.resolved;
            project_id.as_ref().and_then(|id| resolved.get(id).cloned())
        };
        let refreshed = self.refresh_summary_choice(true);
        let Some(project_id) = project_id.filter(|id| !id.is_empty()) else {
            return;
        };
        self.summary_scheduler.request(&project_id);
        // The first writer found for a project is no change of the settings.
        if let (Some(previous), Some(refreshed)) = (previous, refreshed) {
            let service = Arc::clone(self);
            let project_id = project_id.clone();
            self.runtime.spawn(async move {
                // Compared with what this refresh found, because a newer one may have begun since.
                let found = refreshed.await.ok().flatten();
                let has_changed = found.is_some_and(|choice| choice != previous);
                // Another writer may do what the last one could not.
                if has_changed && !service.is_disposed() {
                    service.summary_scheduler.end_backoff(&project_id);
                    service.summary_scheduler.request(&project_id);
                }
            });
        }
        self.queue_record_sweeps(&project_id);
    }

    /// The open project comes first. One whose folder is gone is left out.
    pub(super) async fn request_every_project(&self) {
        if self.is_disposed() || !self.summaries_enabled() {
            return;
        }
        let open = self.open_project_id();
        let projects = self.registered_projects();
        let (first, others): (Vec<_>, Vec<_>) = projects
            .into_iter()
            .partition(|project| Some(&project.id) == open.as_ref());
        for project in first.into_iter().chain(others) {
            let is_there = path_exists(&self.parts.files, project.path).await;
            if is_there && !self.is_disposed() {
                self.summary_scheduler.request(&project.id);
            }
        }
    }

    pub(super) fn summary_activity(&self, project_id: &str) -> SummaryActivity {
        let status = self.summary_scheduler.status(project_id);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a wait in milliseconds fits a JavaScript number"
        )]
        let wait =
            |retry_at: i64| Number::new((retry_at - self.parts.clock.now_ms()).max(0) as f64);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a count of tasks fits a JavaScript number"
        )]
        let skipped = Number::new(self.summary_scheduler.skipped(project_id) as f64);
        SummaryActivity {
            skipped,
            state: status.state,
            retry_in_ms: status.retry_at_ms.map(wait),
            choice: lock(&self.state).summaries.choice.clone(),
        }
    }

    /// The same, for a map that shows it from now on.
    pub(super) fn show_summary_activity(&self, project_id: &str) -> SummaryActivity {
        let activity = self.summary_activity(project_id);
        let key = key_of(&activity);
        let mut state = lock(&self.state);
        state
            .shown_summary_activity
            .insert(project_id.to_owned(), key);
        activity
    }

    /// Has the map read a project again when its summaries are in another state than it shows. A pass that
    /// ends at once is not worth it, so it waits a moment.
    fn push_summary_activity(self: &Arc<Self>, project_id: &str) {
        let project = project_id.to_owned();
        self.arm_once(
            Timer::SummaryPush,
            project_id,
            SUMMARY_PUSH_DEBOUNCE,
            move |service| {
                let key = key_of(&service.summary_activity(&project));
                let is_new = {
                    let mut state = lock(&service.state);
                    // No map shows a project that none has read.
                    let shown = state.shown_summary_activity.get_mut(&project);
                    shown.is_some_and(|shown| std::mem::replace(shown, key) != key)
                };
                if is_new {
                    service.parts.graph.notify_changed(&project);
                }
            },
        );
    }

    /// Finds out who writes the summaries, unless that is known.
    pub(super) fn ensure_summary_choice(self: &Arc<Self>) {
        let is_unknown = lock(&self.state).summaries.choice.is_none();
        if is_unknown {
            // The status shows it once it is known.
            drop(self.refresh_summary_choice(false));
        }
    }
}
