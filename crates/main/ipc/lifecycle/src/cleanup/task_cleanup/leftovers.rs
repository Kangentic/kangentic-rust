//! What tasks leave running: it is stopped or named, before their folders go.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli::cli_target::parse_stored_cli_target;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::AbortSignal;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_git_worktrees::removal::worktree_removal::WorktreeRemovalCaller;
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_shared_types::{LeftoverProcessOutcome, StoredCliTarget};
use kangentic_transition_engine::cleanup::cleanup_outside::{
    EndedTask, LateEntries, LeftoverSweep,
};

use super::outside::{ReapCaller, ReapRequest};
use super::{DoneRetry, TaskCleanup, given};
use crate::app::Failure;
use crate::cleanup::reap_verdict::{ReapVerdict, reap_verdict_of};
use crate::command_terminals::command_terminal_leftovers::ReapReportHold;
use crate::detach;

/// The options of `reapTaskLeftovers`.
#[derive(Clone)]
pub struct ReapOptions {
    /// More distros to look in than those the tasks' sessions name.
    pub wsl_distros: Vec<String>,
    pub skip_stop_script: bool,
    /// Calls off the wait for the Stop script.
    pub signal: Option<AbortSignal>,
    /// Told, once, that it did not get to the end.
    pub on_incomplete: Option<Rc<dyn Fn()>>,
    pub caller: ReapCaller,
    /// A failure is reported only once the next look failed too.
    pub report_hold: Option<Rc<dyn ReapReportHold>>,
}

impl ReapOptions {
    #[must_use]
    pub fn of(caller: ReapCaller) -> Self {
        Self {
            wsl_distros: Vec::new(),
            skip_stop_script: false,
            signal: None,
            on_incomplete: None,
            caller,
            report_hold: None,
        }
    }
}

impl TaskCleanup {
    /// `reapTaskLeftovers`: stops what the tasks left running, says what it stopped and what it kept, and answers
    /// which tasks still have a program in their worktree. It never fails.
    ///
    /// The tasks' terminals have to be over, and their worktrees still there.
    pub async fn reap_task_leftovers(
        &self,
        project_path: Option<&str>,
        tasks: &[TerminalStopTask],
        options: ReapOptions,
    ) -> ReapVerdict {
        if tasks.is_empty() {
            return ReapVerdict::default();
        }
        let task_ids: Vec<String> = tasks.iter().map(|task| task.id.clone()).collect();
        self.stop_background_sessions(project_path, &task_ids).await;
        if !options.skip_stop_script {
            self.stop_scripts
                .stop_before_reap(project_path, tasks, options.signal.as_ref())
                .await;
        }
        let _in_flight = self.leftovers.begin_reap();
        let is_told = Cell::new(false);
        let on_incomplete = options.on_incomplete.clone();
        let note_incomplete: Rc<dyn Fn()> = Rc::new(move || {
            if !is_told.replace(true)
                && let Some(on_incomplete) = &on_incomplete
            {
                on_incomplete();
            }
        });
        let stopping_enabled = self.is_stopping_enabled();
        if let Some(previews) = self.previews.as_ref().filter(|_| stopping_enabled) {
            let worktrees = tasks
                .iter()
                .filter_map(|task| given(task.worktree_path.as_deref()));
            let worktrees: Vec<String> = worktrees.map(str::to_owned).collect();
            previews.stop(&worktrees).await;
        }
        let titles = tasks
            .iter()
            .filter_map(|task| Some((task.id.clone(), given(task.title.as_deref())?.to_owned())));
        let titles: Rc<HashMap<String, String>> = Rc::new(titles.collect());
        let ended = |task: &TerminalStopTask| EndedTask {
            id: task.id.clone(),
            worktree_path: task.worktree_path.clone(),
        };
        let mut wsl_distros = options.wsl_distros;
        wsl_distros.extend(self.wsl_cli_distros_of(project_path, &task_ids));
        let request = ReapRequest {
            project_path: project_path.map(str::to_owned),
            tasks: tasks.iter().map(ended).collect(),
            stop: stopping_enabled,
            wsl_distros,
            caller: options.caller,
            report_hold: options.report_hold,
            on_incomplete: note_incomplete.clone(),
            on_late: self.on_late_entries(project_path, &titles, stopping_enabled),
        };
        match self.sessions.reap_task_processes(request).await {
            Ok(entries) => {
                self.leftovers.publish(
                    &self.main_window,
                    &entries,
                    &titles,
                    stopping_enabled,
                    project_path,
                );
                reap_verdict_of(&entries)
            }
            Err(error) => {
                self.report("leftover_reap", &error);
                tracing::warn!(
                    "[TASK-REAP] Leftover reap failed for {} task(s) (non-fatal): {error}",
                    tasks.len()
                );
                note_incomplete();
                ReapVerdict::default()
            }
        }
    }

    fn is_stopping_enabled(&self) -> bool {
        self.settings.global().stop_leftover_processes
    }

    /// Says what is found after the answer. A program that is gone by then no longer holds the worktree of its task.
    fn on_late_entries(
        &self,
        project_path: Option<&str>,
        titles: &Rc<HashMap<String, String>>,
        stopping_enabled: bool,
    ) -> LateEntries {
        let (cleanup, titles) = (self.clone(), titles.clone());
        let project_path = project_path.map(str::to_owned);
        Rc::new(move |entries: &[LeftoverEntry]| {
            let path = project_path.as_deref();
            cleanup.leftovers.publish(
                &cleanup.main_window,
                entries,
                &titles,
                stopping_enabled,
                path,
            );
            let stopped = entries
                .iter()
                .filter(|entry| entry.outcome == LeftoverProcessOutcome::Stopped);
            let stopped: IndexSet<String> = stopped.map(|entry| entry.task_id.clone()).collect();
            for task_id in stopped {
                let (cleanup, project_path) = (cleanup.clone(), project_path.clone());
                // Nobody waits: the retry takes the task's lock, which the caller of the reap may have.
                detach(&*cleanup.background.clone(), async move {
                    let retry = DoneRetry::of(WorktreeRemovalCaller::DoneRetryLateReap);
                    cleanup
                        .retry_done_worktree_removal(project_path.as_deref(), &task_id, retry)
                        .await;
                });
            }
        })
    }

    /// The id of the project in this folder, when its database is open.
    pub(super) fn open_project_at(&self, project_path: &str) -> Result<Option<String>, Failure> {
        let projects = self.repos.projects.list()?;
        let project = projects
            .into_iter()
            .find(|project| project.path == project_path);
        Ok(project
            .map(|project| project.id)
            .filter(|project_id| self.repos.databases.open(project_id).is_some()))
    }

    /// `wslCliDistrosOf`: the distros that the tasks' sessions ran a CLI in.
    fn wsl_cli_distros_of(&self, project_path: Option<&str>, task_ids: &[String]) -> Vec<String> {
        let Some(project_path) = given(project_path).filter(|_| self.platform.is_windows()) else {
            return Vec::new();
        };
        if task_ids.is_empty() {
            return Vec::new();
        }
        self.read_cli_distros(project_path, task_ids)
            .unwrap_or_else(|error| {
                self.report("wsl_distros_read", &*error);
                tracing::warn!(
                    "[TASK-REAP] could not read the distros the tasks ran a CLI in (non-fatal): {error}"
                );
                Vec::new()
            })
    }

    fn read_cli_distros(
        &self,
        project_path: &str,
        task_ids: &[String],
    ) -> Result<Vec<String>, Failure> {
        let project_id = self.open_project_at(project_path)?;
        let Some(repos) = project_id.and_then(|project_id| self.repos.when_open(&project_id))
        else {
            return Ok(Vec::new());
        };
        let targets = repos.sessions().list_cli_targets_of_tasks(task_ids)?;
        let distros = targets
            .iter()
            .filter_map(|raw| match parse_stored_cli_target(Some(raw))? {
                StoredCliTarget::StoredWslCliTarget(target) => Some(target.distro),
                StoredCliTarget::StoredSshCliTarget(_) => None,
            });
        let distros: IndexSet<String> = distros.collect();
        Ok(distros.into_iter().collect())
    }

    /// `leftoverSweepOptions`: what the sweep at a project's open wants to know, and whom it tells.
    #[must_use]
    pub fn leftover_sweep(&self, project_path: &str) -> ProjectLeftoverSweep {
        ProjectLeftoverSweep {
            cleanup: self.clone(),
            project_path: project_path.to_owned(),
        }
    }
}

/// The [`LeftoverSweep`] of one project.
#[derive(Debug, Clone)]
pub struct ProjectLeftoverSweep {
    cleanup: TaskCleanup,
    project_path: String,
}

impl LeftoverSweep for ProjectLeftoverSweep {
    fn is_stopping_enabled(&self) -> bool {
        self.cleanup.is_stopping_enabled()
    }

    fn report(&self, entries: &[LeftoverEntry], task_titles: &IndexMap<String, String>) {
        let titles = task_titles
            .iter()
            .map(|(task_id, title)| (task_id.clone(), title.clone()));
        let cleanup = &self.cleanup;
        cleanup.leftovers.publish(
            &cleanup.main_window,
            entries,
            &titles.collect(),
            // The sweep's only caller always says true, whatever the setting is by now.
            true,
            Some(&self.project_path),
        );
    }

    fn keep(&self, entries: &[LeftoverEntry]) {
        self.cleanup
            .leftovers
            .remember_left(entries, &self.project_path);
    }

    fn wsl_distros_of(&self, task_ids: &[String]) -> Result<Vec<String>, Caught> {
        Ok(self
            .cleanup
            .wsl_cli_distros_of(Some(&self.project_path), task_ids))
    }
}
