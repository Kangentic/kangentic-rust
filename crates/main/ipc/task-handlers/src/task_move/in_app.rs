//! What a move asks of `kangentic-ipc-task-lifecycle` and of the worktrees, behind the traits of `outside.rs`.

use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_automations::{AbortSignal, AutomationRunSummary};
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::git::git_queue::GitQueuePriority;
use kangentic_git_worktrees::git::remote_worktree::WorktreeOwner;
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeRemovalCaller, WorktreeRemovalOptions, WorktreeRemovalProfile,
};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{
    EarlyLauncher, RowOptions, SettingsLane, SpawnRequest, resolve_init_script_mode,
    setup_still_running_for,
};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::report_move_spawn_failure;
use kangentic_ipc_task_lifecycle::cleanup::reap_verdict::ReapVerdict;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::ReapCaller;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::{
    CleanupOptions, DONE_REMOVAL_RETRY_SCHEDULE, ProjectOfTask, ReapOptions, TaskCleanup,
    WorktreeDeletion,
};
use kangentic_ipc_task_lifecycle::messages::auto_command_outcome::{
    AutoCommandOutcomes, MessagedTask,
};
use kangentic_ipc_task_lifecycle::worktrees::task_git::outside::{
    EarlyStart, LockRequest, TaskWorktrees,
};
use kangentic_ipc_task_lifecycle::worktrees::task_git::{
    CheckoutOptions, EnsureOptions, InitScriptMode, SharedTask,
};
use kangentic_shared_types::{LaunchStartPath, Swimlane, Task};
use kangentic_transition_engine::messages::terminal_submit_scheduler::InjectionReport;
use kangentic_transition_engine::transition_engine::{GroupColumns, GroupOptions};

use super::outside::{
    ColumnGroup, ColumnGroups, CommandOutcomes, EarlyLaunch, MoveStart, MoveStarts, StaleWorktrees,
    StartTold, TaskCleanups, Work,
};
use crate::app::{Failure, Held};
use crate::sessions::launches::{TaskProject, TokenOf};
use crate::sessions::launches_in_app::AppLaunches;

/// `settingsSourceLane: fromLane ?? null`
fn settings_lane(from_lane: Option<Swimlane>) -> SettingsLane {
    from_lane.map_or(SettingsLane::Nowhere, |lane| {
        SettingsLane::Of(Box::new(lane))
    })
}

impl MoveStarts for AppLaunches {
    fn init_script_mode(&self, launch: EarlyLaunch) -> Result<Option<InitScriptMode>, Failure> {
        let project_path = launch.project.path;
        let launcher = EarlyLauncher {
            spawns: self.spawns.clone(),
            task_id: launch.task_id,
            to_lane: launch.to_lane,
            settings_lane: settings_lane(launch.settings_source_lane),
            project_id: launch.project.id,
            project_path: project_path.clone(),
            explicit_start: false,
            start_path: None,
            signal: launch.signal,
        };
        let settings = &*self.spawns.engines.settings;
        Ok(resolve_init_script_mode(
            settings,
            project_path.as_deref(),
            launcher.into_launch(),
        ))
    }

    fn ensure_worktree(
        &self,
        project: &TaskProject,
        task: &SharedTask,
        init_script: Option<InitScriptMode>,
        told: StartTold,
    ) -> Work<'static, EarlyStart> {
        let (git, project, task) = (self.git.clone(), project.clone(), task.clone());
        Box::pin(async move {
            let stop = TokenOf::from(&told.signal);
            let options = EnsureOptions {
                signal: Some(stop.token.clone()),
                on_progress: Some(told.on_progress),
                on_wait_progress: Some(told.on_wait_progress),
                project_id: Some(project.id.clone()),
                init_script,
            };
            // The original takes the tables here, which opens a project that was closed since the move.
            drop(git.repos.of(Some(&project.id))?);
            let rows = git.repos.rows(&project.id);
            let making = git.ensure_worktree(&task, &rows, project.path.as_deref(), options);
            Ok(making.await?)
        })
    }

    fn setup_still_running(
        &self,
        project_path: Option<&str>,
        init_script: Option<&InitScriptMode>,
        new_worktree: Option<&str>,
    ) -> Option<String> {
        let settings = &*self.spawns.engines.settings;
        setup_still_running_for(
            settings,
            &*self.git.worktrees,
            project_path,
            init_script,
            new_worktree,
        )
    }

    fn ensure_branch(
        &self,
        project: &TaskProject,
        task: &SharedTask,
        told: StartTold,
    ) -> Work<'static, ()> {
        let (git, project, task) = (self.git.clone(), project.clone(), task.borrow().clone());
        Box::pin(async move {
            let stop = TokenOf::from(&told.signal);
            let options = CheckoutOptions {
                signal: Some(stop.token.clone()),
                on_progress: Some(told.on_progress),
                on_wait_progress: Some(told.on_wait_progress),
                project_id: Some(project.id.clone()),
            };
            let checking_out = git.ensure_branch_checkout(&task, project.path.as_deref(), &options);
            Ok(checking_out.await?)
        })
    }

    fn start(&self, start: MoveStart) -> Work<'static, ()> {
        let (spawns, project) = (self.spawns.clone(), start.project);
        let request = SpawnRequest {
            from_swimlane_id: Some(start.from_swimlane_id),
            settings_lane: settings_lane(start.settings_source_lane),
            skip_prompt_template: start.skip_prompt_template,
            signal: start.signal,
            continuation_prompt: start.continuation_prompt,
            suppress_auto_command: start.suppress_auto_command,
            move_carries_message: start.move_carries_message,
            lifts_idle_pause: start.lifts_idle_pause,
            early_agent: start.early_agent,
            setup_still_running: start.setup_still_running,
            ..SpawnRequest::new(
                &project.id,
                project.path.as_deref(),
                start.task,
                start.to_lane,
            )
        };
        Box::pin(async move { spawns.spawn(request).await })
    }

    fn report_failure(&self, task: &Task, error: &(dyn std::error::Error + 'static)) {
        report_move_spawn_failure(&*self.spawns.launches, task, error, LaunchStartPath::Board);
    }
}

impl ColumnGroups for AppLaunches {
    fn run(&self, group: ColumnGroup) -> Work<'static, AutomationRunSummary> {
        let project = &group.project;
        let automations = self
            .spawns
            .engines
            .of(&project.id, project.path.as_deref())
            .automations;
        Box::pin(async move {
            let rest = RowOptions {
                agent_paused: group.agent_paused,
                agent_ending_reason: group.agent_ending_reason,
                on_progress: Some(group.on_progress),
                ..RowOptions::new(
                    group.signal,
                    group.deliver_to_agent,
                    group.show_notification,
                )
            };
            let options = GroupOptions {
                columns: GroupColumns {
                    from: group.from_column.as_ref(),
                    to: group.to_column.as_ref(),
                },
                already_delivered: group.already_delivered,
                ..GroupOptions::new(rest)
            };
            let running = automations.run(&group.task, &group.lane, group.trigger, options);
            Ok(running.await?)
        })
    }
}

impl CommandOutcomes for AutoCommandOutcomes {
    fn report(
        &self,
        project_id: &str,
        task: &Task,
        report: &InjectionReport,
    ) -> Result<(), Failure> {
        let messaged = MessagedTask {
            project_id: Some(project_id),
            id: &task.id,
            title: &task.title,
        };
        Self::report(self, messaged, report)
    }
}

impl TaskCleanups for TaskCleanup {
    fn clean_up<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        signal: &'a AbortSignal,
        keep_shell_panes: bool,
    ) -> Work<'a, ()> {
        Box::pin(async move {
            let of = ProjectOfTask {
                id: Some(&project.id),
                path: project.path.as_deref(),
            };
            let options = CleanupOptions {
                signal: Some(signal.clone()),
                keep_shell_panes,
            };
            let rows = self.repos.rows(&project.id);
            self.cleanup_task_resources(task, &rows, of, &options).await
        })
    }

    fn reap<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        signal: &'a AbortSignal,
    ) -> Work<'a, ReapVerdict> {
        Box::pin(async move {
            let ended = TerminalStopTask {
                id: task.id.clone(),
                worktree_path: task.worktree_path.clone(),
                title: Some(task.title.clone()),
            };
            let options = ReapOptions {
                signal: Some(signal.clone()),
                ..ReapOptions::of(ReapCaller::DoneMove)
            };
            let project_path = project.path.as_deref();
            Ok(self
                .reap_task_leftovers(project_path, &[ended], options)
                .await)
        })
    }

    fn delete_worktree<'a>(
        &'a self,
        project: &'a TaskProject,
        task: &'a Task,
        reap_left_running: bool,
    ) -> Work<'a, bool> {
        Box::pin(async move {
            let deletion = WorktreeDeletion {
                caller: Some(WorktreeRemovalCaller::DoneFallback),
                reap_left_running,
                stayed_for_ms: None,
            };
            let rows = self.repos.rows(&project.id);
            self.delete_task_worktree(task, &rows, project.path.as_deref(), deletion)
                .await
        })
    }

    fn retry_removal(&self, project_path: Option<&str>, task_id: &str, reap_left_running: bool) {
        let steps: &[Duration] = &DONE_REMOVAL_RETRY_SCHEDULE;
        self.schedule_done_worktree_removal_retry(project_path, task_id, steps, reap_left_running);
    }
}

impl StaleWorktrees for Worktrees {
    fn exists(&self, path: &str) -> bool {
        std::path::Path::new(path).exists()
    }

    fn is_creation_in_flight(&self, worktree_path: &str) -> bool {
        self.is_worktree_creation_in_flight(worktree_path)
    }

    fn is_marked_for_another_task<'a>(
        &'a self,
        worktree_path: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, bool> {
        Box::pin(Self::is_marked_for_another_task(
            self,
            worktree_path,
            task_id,
        ))
    }

    fn lock<'a>(&'a self, project_path: &'a str, label: String) -> Work<'a, Held> {
        let request = LockRequest {
            priority: GitQueuePriority::User,
            label,
            on_wait_progress: None,
        };
        let locking = TaskWorktrees::lock(self, project_path, request);
        Box::pin(async move { Ok(locking.await?) })
    }

    fn remove<'a>(
        &'a self,
        project_path: &'a str,
        worktree_path: &'a str,
        task_id: &'a str,
        branch: &'a str,
    ) -> Work<'a, ()> {
        Box::pin(async move {
            let options = WorktreeRemovalOptions {
                profile: WorktreeRemovalProfile::Moderate,
                caller: Some(WorktreeRemovalCaller::StaleCleanup),
                ..WorktreeRemovalOptions::of(WorktreeOwner {
                    id: task_id.to_owned(),
                    branch: Some(branch.to_owned()),
                })
            };
            let manager = Self::manager(self, project_path).await?;
            manager.remove_worktree(worktree_path, &options).await?;
            Ok(())
        })
    }

    fn prune<'a>(&'a self, project_path: &'a str) -> Work<'a, ()> {
        Box::pin(async move {
            Ok(Self::manager(self, project_path)
                .await?
                .prune_worktrees()
                .await?)
        })
    }

    fn remove_branch_if_nothing_lost<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> Work<'a, bool> {
        Box::pin(async move {
            let manager = Self::manager(self, project_path).await?;
            Ok(manager.remove_branch_if_nothing_lost(branch).await)
        })
    }

    fn schedule_prune(&self, project_path: &str) {
        self.schedule_background_prune(project_path);
    }
}
