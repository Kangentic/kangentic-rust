//! `adoptSpareWorktree`: a worktree that was made ahead of time, as the task's own.

use kangentic_git_worktrees::WorktreeError;
use kangentic_git_worktrees::create::spare_worktree::{SpareInputs, first_line_of};

use super::outside::{EarlyStart, ProjectWorktrees, SpareClaims, SpareRequest, TakenSpare, Told};
use super::worktree::{InitScriptMode, Launch, WorktreeStart, setup_of};
use crate::worktrees::spare_worktrees::{is_unplaced, spare_inputs};

impl WorktreeStart {
    /// What a spare for this task is made with. `None` when it cannot take one.
    async fn spare_inputs(&self) -> Option<SpareInputs> {
        let task = self.task.borrow().clone();
        let enabled = self.config.worktrees_enabled;
        let is_eligible = is_unplaced(&task)
            && self
                .git
                .worktrees
                .may_have_worktree(&task, &self.project_path, enabled)
                .await;
        if !is_eligible || self.on_host {
            return None;
        }
        let git = self.git.settings.effective(&self.project_path).git.clone();
        spare_inputs(git, || {
            self.git.settings.default_base_branch(&self.project_path)
        })
    }

    /// The agent that started in the spare, if there is a spare. Without one the task's worktree is made anew.
    pub(super) async fn adopt_spare(
        &self,
        manager: &dyn ProjectWorktrees,
        worktree_path: &str,
        told: &Told,
    ) -> Result<Option<EarlyStart>, WorktreeError> {
        let Some(spares) = &self.git.spares else {
            return Ok(None);
        };
        let Some(inputs) = self.spare_inputs().await else {
            return Ok(None);
        };
        self.could_take_spare.set(true);
        let script = inputs.init_script.clone();
        let request = {
            let task = self.task.borrow();
            SpareRequest {
                project_path: self.project_path.clone(),
                task_id: task.id.clone(),
                task_title: task.title.clone(),
                worktree_path: worktree_path.to_owned(),
                inputs,
                hooks: (spares.hooks)(&self.project_path),
                told: told.clone(),
            }
        };
        let Some(taken) = spares.pool.claim(request).await? else {
            return Ok(None);
        };
        let mut launch = Launch::default();
        let error = match self
            .move_into(&*spares.pool, manager, &taken, &script, &mut launch)
            .await
        {
            Ok(agent) => return Ok(Some(agent)),
            Err(error) => error,
        };
        launch.discard().await;
        spares
            .pool
            .discard(&self.project_path, &taken.result.worktree_path)
            .await?;
        let is_called_off = |signal: &tokio_util::sync::CancellationToken| signal.is_cancelled();
        if error.is_abort() || self.options.signal.as_ref().is_some_and(is_called_off) {
            return Err(error);
        }
        tracing::warn!(
            "[SPARE] claim failed for task {}, creating a fresh worktree: {}",
            self.short_id(),
            first_line_of(&error)
        );
        Ok(None)
    }

    /// Brings the spare up to date: its files, and what the setup script does since it was made.
    async fn move_into(
        &self,
        pool: &dyn SpareClaims,
        manager: &dyn ProjectWorktrees,
        taken: &TakenSpare,
        script: &str,
        launch: &mut Launch,
    ) -> Result<EarlyStart, WorktreeError> {
        let setup = setup_of(&self.config);
        let path = taken.result.worktree_path.as_str();
        // Without a script nothing runs here that a build would slow down.
        if !script.is_empty() {
            pool.yield_builds();
        }
        manager
            .copy_files(path, &setup, self.options.signal.clone())
            .await?;
        manager.link_folders(path, &setup).await;
        if let Some(InitScriptMode::HoldPrompt(start)) = &self.script_mode {
            *launch = self.launch(start, path);
        }
        let started_at = self.git.timers.now_ms();
        manager.run_init_script(path, &setup, self.told()).await?;
        let catch_up_ms = self.git.timers.now_ms() - started_at;
        let agent = launch.agent().await;
        self.record(&taken.result)?;
        tracing::info!(
            "[SPARE] task {} adopted {} on {}",
            self.short_id(),
            taken.result.worktree_folder,
            taken.result.branch_name
        );
        if !script.is_empty() {
            pool.note_catch_up(
                &self.project_path,
                script,
                catch_up_ms,
                taken.build_install_ms,
            )
            .await;
        }
        Ok(agent)
    }
}
