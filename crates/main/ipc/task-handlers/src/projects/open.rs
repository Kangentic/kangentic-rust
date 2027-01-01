//! A project is shown: `PROJECT_OPEN`, `openProjectByPath`, and what is brought in order the first time.

use std::collections::HashSet;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::shared::paths::replace_path_prefix;
use kangentic_analytics::analytics::usage::bucket_task_count;
use kangentic_config::config::{log_has_details_reason, team_not_applied_warning};
use kangentic_database::DEFAULT_SWIMLANES;
use kangentic_db_repositories::{AttachmentRepository, BacklogAttachmentRepository};
use kangentic_diagnostics::logs::project_log::{
    ProjectLogTarget, run_with_project_log, with_project_log,
};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::projects::project_create::find_project_at_path;
use kangentic_ipc_task_lifecycle::projects::recovery_report::{
    RecoveryPass, report_recovery_pass_failure,
};
use kangentic_ipc_task_lifecycle::projects::tool_breakdown_repair::ToolBreakdownRepair;
use kangentic_protocol::events::event::BoardChange;
use kangentic_shared_types::ipc::{
    PROJECT_BEING_DELETED_PREFIX, PROJECT_NOT_FOUND_PREFIX, PROJECT_PATH_MISSING_PREFIX,
};
use kangentic_shared_types::{Project, ProjectOpenByPathOverrides};

use super::{
    BoardSnapshot, OwnedSweeps, ProjectAutoSpawn, ProjectMessages, ProjectParts, Standing, host_of,
};
use crate::app::{Failure, HANDLER_STEP, TaskBoardChange};

/// Whose log the lines of work on a project go to.
pub(super) fn log_of(project: &Project) -> ProjectLogTarget {
    ProjectLogTarget::new(&project.name, None)
}

impl ProjectParts {
    pub(super) fn report_pass(&self, pass: RecoveryPass, error: &Failure) {
        report_recovery_pass_failure(&*self.reports, pass, &**error);
    }

    fn cold_open_failed(&self, error: &Failure) {
        tracing::error!("[PROJECT_OPEN] Cold open failed: {error}");
        self.report_pass(RecoveryPass::ColdOpen, error);
    }

    /// Goes on with work that nobody waits for.
    pub(super) fn go_on(&self, project: &Project, work: impl Future<Output = ()> + 'static) {
        self.background
            .spawn(Box::pin(with_project_log(log_of(project), work)));
    }

    /// `getProjectDb`, for a project whose database has to open now.
    pub(super) fn open_database(&self, project_id: &str) -> Result<(), Failure> {
        drop(self.repos.databases.get(project_id)?);
        Ok(())
    }

    /// `healMovedAttachments`
    fn heal_attachments(&self, project: &Project) {
        let healing = || {
            let database = self.repos.databases.get(&project.id)?;
            let (stamps, files) = (&*self.repos.stamps, &*self.repos.attachment_files);
            let replace = |path: &str, from: &str, to: &str| {
                replace_path_prefix(path, from, to, self.platform)
            };
            let of_tasks = AttachmentRepository::new(&database, stamps, files);
            let of_items = BacklogAttachmentRepository::new(&database, stamps, files);
            Ok::<_, Failure>(
                of_tasks.heal_moved_files(&project.path, &replace)?
                    + of_items.heal_moved_files(&project.path, &replace)?,
            )
        };
        match healing() {
            Ok(0) => {}
            Ok(healed) => tracing::info!(
                "[PROJECT_OPEN] Pointed {healed} attachment(s) at the project's current folder"
            ),
            Err(error) => self.report_pass(RecoveryPass::AttachmentHeal, &error),
        }
    }

    /// `notifyRunsInterrupted`
    fn tell_interrupted(&self, project_id: &str, count: usize) {
        if count > 0 && !self.window.is_destroyed() {
            self.window.runs_interrupted(project_id, count);
        }
    }

    /// `startIssueTitleRefresh`
    fn start_issue_titles(self: &Rc<Self>, project: &Project) {
        let refresh = self.passes.refresh_issue_titles(&project.id);
        let (parts, opened) = (self.clone(), project.clone());
        self.go_on(project, async move {
            let telling = async {
                let task_ids = refresh.await?;
                if task_ids.is_empty() || parts.app.is_shutting_down() {
                    return Ok(());
                }
                parts.window.links_changed(&opened.id)?;
                let change = TaskBoardChange {
                    change: BoardChange::TaskUpdated,
                    ids: task_ids,
                };
                parts.announcer.board_change(Some(&opened.id), &change);
                Ok::<_, Failure>(())
            };
            if let Err(error) = telling.await {
                tracing::error!(
                    "[PROJECT_OPEN] Issue title refresh failed for {}: {error}",
                    opened.name
                );
                parts.report_pass(RecoveryPass::IssueTitles, &error);
            }
        });
    }

    /// `scheduleIssueTitleRefresh`, for a project that was open before.
    fn schedule_issue_titles(self: &Rc<Self>, project: &Project) {
        let (parts, opened) = (self.clone(), project.clone());
        self.go_on(project, async move {
            if parts.app.is_shutting_down() {
                return;
            }
            let existing = parts.repos.databases.existing(&opened.id);
            match existing.map(|database| database.is_some()) {
                Ok(true) => parts.start_issue_titles(&opened),
                Ok(false) => {}
                Err(error) => {
                    tracing::error!(
                        "[PROJECT_OPEN] Issue title refresh could not start for {}: {error}",
                        opened.name
                    );
                    parts.report_pass(RecoveryPass::IssueTitles, &error.into());
                }
            }
        });
    }

    /// `runStartupCleanup`
    fn start_cleanup(
        self: &Rc<Self>,
        project: &Project,
        owned: Option<&dyn OwnedSweeps>,
    ) -> Result<(), Failure> {
        let Some(owned) = owned else {
            let interrupted = self.passes.sweep_automation_runs(project);
            self.tell_interrupted(&project.id, interrupted);
            return Ok(());
        };
        let keep: HashSet<String> = if host_of(project).is_some() {
            let terminals = self.hosted_terminals.list(&project.id)?.into_iter();
            terminals.map(|terminal| terminal.session_id).collect()
        } else {
            HashSet::new()
        };
        let cleaning = owned.clean_stale(keep);
        let (parts, opened) = (self.clone(), project.clone());
        self.go_on(project, async move {
            match cleaning.await {
                Ok(interrupted) => parts.tell_interrupted(&opened.id, interrupted),
                Err(error) => {
                    tracing::error!(
                        "[PROJECT_OPEN] Resource cleanup failed for {}: {error}",
                        opened.name
                    );
                    parts.report_pass(RecoveryPass::ResourceCleanup, &error);
                }
            }
        });
        owned.sweep_spares();
        Ok(())
    }

    /// `deferBoardConfigReconcile`: the board's files are applied after the board is on the screen.
    fn defer_board_config(self: &Rc<Self>, project: &Project) {
        let (parts, opened) = (self.clone(), project.clone());
        self.go_on(project, async move {
            let is_shown = || parts.shown.id().as_deref() == Some(opened.id.as_str());
            if !is_shown() {
                return;
            }
            if let Some(read) = parts.board.ready_for_reconcile() {
                read.await;
                if !is_shown() {
                    return;
                }
            }
            let warnings = parts.reconcile_board_config().await;
            if !is_shown() {
                return;
            }
            parts.board.send_open_warnings(&opened.id, warnings);
        });
    }

    async fn reconcile_board_config(&self) -> Vec<String> {
        let translate = self.translate;
        let not_applied = |reason: String| vec![translate(&team_not_applied_warning(&reason))];
        if let Some(blocked) = self.board.blocked_reason() {
            return not_applied(translate(&blocked));
        }
        let warnings = match self.board.reconcile().await {
            Ok(warnings) => warnings,
            Err(error) => {
                tracing::error!("[PROJECT_OPEN] Deferred board config work failed: {error}");
                self.report_pass(RecoveryPass::DeferredBoardConfig, &error.into());
                return not_applied(translate(&log_has_details_reason()));
            }
        };
        for warning in &warnings {
            tracing::warn!("[BOARD_CONFIG] Initial reconcile: {warning}");
        }
        warnings
    }

    /// `scheduleBoardSnapshot`: counts the shape of the board, once for each project while the app runs.
    fn schedule_board_snapshot(self: &Rc<Self>, project: &Project) {
        if !self.opened.add_snapshotted(&project.id) {
            return;
        }
        let (parts, opened) = (self.clone(), project.clone());
        self.go_on(project, async move {
            if parts.app.is_shutting_down() {
                return;
            }
            parts.board.read_files(&opened.path).await;
            match parts.board_snapshot(&opened) {
                Ok(snapshot) => parts.started.count_board(&snapshot),
                Err(error) => tracing::warn!("[ANALYTICS] board_snapshot failed: {error}"),
            }
        });
    }

    fn board_snapshot(&self, project: &Project) -> Result<BoardSnapshot, Failure> {
        let (lanes, task_count) = {
            let repos = self.repos.of(Some(&project.id))?;
            (repos.swimlanes().list_all()?, repos.tasks().count_all()?)
        };
        let is_default = |name: &str| DEFAULT_SWIMLANES.iter().any(|lane| lane.name == name);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a count of rows"
        )]
        let task_count = task_count.get() as u64;
        Ok(BoardSnapshot {
            columns: lanes.len(),
            custom_columns: lanes.len() != DEFAULT_SWIMLANES.len()
                || lanes.iter().any(|lane| !is_default(&lane.name)),
            task_bucket: bucket_task_count(task_count),
            profiles: self.board.profiles(&project.path)?.len(),
        })
    }

    /// Makes the project the one that is shown, and starts what both ways to open it start.
    fn show(self: &Rc<Self>, project: &Project) -> Result<(), Failure> {
        self.rows.update_last_opened(&project.id)?;
        self.shown.show(&project.id, &project.path);
        let ignoring = self.started.ensure_local_ignores(&project.path);
        self.background.spawn(ignoring);
        self.board.attach(&project.id, &project.path);
        self.defer_board_config(project);
        Ok(())
    }

    fn start_schedules(&self, project: &Project) {
        self.started.apply_runtime_config(&project.path);
        self.started.start_pull_request_refresh(project);
        self.started.start_fetches(project);
    }
}

impl ProjectMessages {
    /// `verifyOwnershipAtOpen`. It begins with this call.
    pub(super) fn verify_ownership(
        &self,
        project: &Project,
    ) -> LocalBoxFuture<'static, Result<Standing, Failure>> {
        let verifying = self.parts.passes.verify_ownership(project);
        let name = project.name.clone();
        Box::pin(async move {
            let standing = verifying.await?;
            match &standing {
                Standing::Owned(_) => {}
                Standing::Foreign { owner_database } => tracing::warn!(
                    "[PROJECT_OPEN] {name} belongs to another database ({owner_database}), so nothing is swept or started in it"
                ),
                Standing::Unclaimed => tracing::info!(
                    "[PROJECT_OPEN] Nothing in {name} is swept this open: this database has shown no claim to its folder"
                ),
            }
            Ok(standing)
        })
    }

    /// `runColdOpenPasses`: what a project needs once after the app started. It begins with this call, and its
    /// caller has opened the project's database.
    pub(super) fn cold_open(
        &self,
        project: &Project,
        stops_on_failure: bool,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.parts.heal_attachments(project);
        let verifying = self.verify_ownership(project);
        let (messages, project) = (self.clone(), project.clone());
        Box::pin(async move {
            let parts = &messages.parts;
            let standing = verifying.await?;
            parts.board.read_files(&project.path).await;
            let recovers = !matches!(standing, Standing::Foreign { .. });
            parts.start_issue_titles(&project);
            let recovered = messages.clean_and_resume(&project, &standing).await;
            // The original restores them in a `finally`, after the report of the failure.
            let restore = || {
                if recovers {
                    parts.terminals.start(&project.id);
                } else {
                    parts.terminals.skip(&project.id);
                }
            };
            if let Err(error) = recovered {
                if stops_on_failure {
                    restore();
                    return Err(error);
                }
                tracing::error!("[PROJECT_OPEN] Session recovery failed: {error}");
                parts.report_pass(RecoveryPass::SessionRecovery, &error);
            }
            restore();
            if !recovers {
                return Ok(());
            }
            if let Err(error) = messages.start_agents(&project).await {
                if stops_on_failure {
                    return Err(error);
                }
                tracing::error!("[PROJECT_OPEN] Session reconciliation failed: {error}");
                parts.report_pass(RecoveryPass::SessionReconcile, &error);
            }
            Ok(())
        })
    }

    async fn clean_and_resume(
        &self,
        project: &Project,
        standing: &Standing,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let owned = match standing {
            Standing::Owned(owned) => Some(&**owned),
            Standing::Foreign { .. } | Standing::Unclaimed => None,
        };
        parts.start_cleanup(project, owned)?;
        if matches!(standing, Standing::Foreign { .. }) {
            return Ok(());
        }
        let resume = self.recovery(project, None);
        self.resume_sessions(project, resume).await?;
        if let Some(host_id) = host_of(project) {
            let ending = self.end_unowned_when_connected(host_id);
            let (messages, host_id) = (self.clone(), host_id.to_owned());
            parts.go_on(project, async move {
                ending.await;
                if let Some(hosts) = &messages.parts.hosts
                    && hosts.is_connected(&host_id)
                {
                    hosts.consider_program_update(&host_id);
                }
            });
        }
        Ok(())
    }

    /// `autoSpawnTasks`, which also starts the agents of tasks that never had one.
    pub(super) async fn start_agents(&self, project: &Project) -> Result<(), Failure> {
        let spawn = ProjectAutoSpawn {
            profiles: self.parts.board.profiles(&project.path)?,
            lost_scope: None,
            start_first_agent: Some(self.first_agent_starter(&project.id)),
        };
        self.parts.passes.auto_spawn(project, spawn).await
    }

    /// `startToolBreakdownRepair`
    pub(super) fn start_breakdown_repair(&self, project: &Project) {
        let Some(mark) = self.in_flight.repairs.mark(&project.id) else {
            return;
        };
        let parts = self.parts.clone();
        let opened = project.clone();
        self.parts.go_on(project, async move {
            let _repairing = mark;
            let sessions_folder = parts
                .platform
                .join(&[&opened.path, ".kangentic", "sessions"]);
            let repair = ToolBreakdownRepair {
                databases: parts.repos.databases.clone(),
                stamps: parts.repos.stamps.clone(),
                reports: parts.reports.clone(),
            };
            let replay = |folder: &str, ids: &[String]| parts.passes.replay_tool_breakdowns(folder, ids);
            let name = &opened.name;
            match repair.repair(&opened.id, &sessions_folder, &replay).await {
                Ok(result) => {
                    if result.repaired > 0 {
                        tracing::info!(
                            "[TOOL-BREAKDOWN-REPAIR] {name}: corrected tool durations on {} of {} session records",
                            result.repaired,
                            result.scanned
                        );
                    }
                    if result.unreadable > 0 {
                        tracing::warn!(
                            "[TOOL-BREAKDOWN-REPAIR] {name}: {} event logs could not be read; the next open retries them",
                            result.unreadable
                        );
                    }
                }
                Err(error) => {
                    let tags = [("area", "projects"), ("step", "tool_breakdown_repair")];
                    parts.reports.report(HANDLER_STEP, &*error, &tags, &[]);
                    tracing::error!("[TOOL-BREAKDOWN-REPAIR] {name} failed: {error}");
                }
            }
        });
    }

    /// The project, when it can be opened.
    fn to_open(&self, project_id: &str) -> Result<Project, Failure> {
        let Some(project) = self.parts.rows.get(project_id)? else {
            return Err(
                RefusalError::new(format!("{PROJECT_NOT_FOUND_PREFIX}{project_id}")).into(),
            );
        };
        // Its row is still there, and to open it would make its database again.
        if self.parts.deletions.is_deleting(project_id) {
            let why = format!("{PROJECT_BEING_DELETED_PREFIX}{project_id}");
            return Err(RefusalError::new(why).into());
        }
        if !self.parts.files.exists(&project.path) {
            let why = format!("{PROJECT_PATH_MISSING_PREFIX}{}", project.path);
            return Err(RefusalError::new(why).into());
        }
        Ok(project)
    }

    /// Only what a first board reads: the project is the open one, with its database and its board's files, which are
    /// applied. It is not in the original, whose window comes first. [`Self::open`] does all the rest, once the board can
    /// be used.
    ///
    /// # Errors
    /// Those of [`Self::open`].
    pub fn show_first(&self, project_id: &str) -> Result<(), Failure> {
        let project = self.to_open(project_id)?;
        let parts = &self.parts;
        parts.shown.show(&project.id, &project.path);
        // Each question then says why it has no answer. `open_at_start` fails the same way, and reports it.
        if let Err(error) = parts.open_database(&project.id) {
            tracing::error!("[PROJECT_OPEN] {error}");
        }
        parts.board.attach(&project.id, &project.path);
        // The original is done with it before its page asks for the columns. The files can have changed while no program
        // ran, and nothing tells the page when a column gets another id. A host's file has not been read yet.
        if host_of(&project).is_none()
            && parts.board.blocked_reason().is_none()
            && parts.board.exists()
            && let Err(error) = parts.board.apply_early()
        {
            // `open` tries it again, and shows and reports what is wrong.
            tracing::warn!("[BOARD_CONFIG] The first board has its old columns: {error}");
        }
        Ok(())
    }

    /// `PROJECT_OPEN`: shows the project. What is brought in order the first time follows by itself.
    ///
    /// # Errors
    /// A refusal when there is no such project, it is being deleted, or its folder is gone. Otherwise why the projects cannot be
    /// written.
    pub fn open(&self, project_id: &str) -> Result<(), Failure> {
        let parts = Rc::clone(&self.parts);
        self.open_with(
            project_id,
            move |project, work| parts.go_on(project, work),
            // Kept from the original: nothing catches a failure here, as `openProjectByPath` does.
            |parts, error| parts.started.uncaught(error),
        )
    }

    /// The project that is open when the app starts. As in `openProjectByPath`, the launch has not settled before
    /// its agents are back, and a failure on the way is reported as such.
    ///
    /// # Errors
    /// As [`open`](Self::open).
    pub fn open_at_start(&self, project_id: &str) -> Result<(), Failure> {
        let parts = Rc::clone(&self.parts);
        self.open_with(
            project_id,
            move |project, work| {
                let work = with_project_log(log_of(project), work);
                parts.started.run_boot_work(Box::pin(work));
            },
            ProjectParts::cold_open_failed,
        )
    }

    fn open_with(
        &self,
        project_id: &str,
        run: impl FnOnce(&Project, LocalBoxFuture<'static, ()>),
        failed: impl FnOnce(&ProjectParts, &Failure) + 'static,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let project = self.to_open(project_id)?;
        let is_warm = parts.opened.is_recovered(project_id);
        parts.show(&project)?;
        parts.start_schedules(&project);
        parts.started.start_index(&project);
        parts.schedule_board_snapshot(&project);
        if is_warm {
            parts.schedule_issue_titles(&project);
            return Ok(());
        }
        parts.opened.add_recovered(project_id);
        let messages = self.clone();
        let opened = project.clone();
        let work = async move {
            let parts = &messages.parts;
            let opening = async {
                parts.open_database(&opened.id)?;
                parts.terminals.claim(&opened.id);
                messages.cold_open(&opened, false).await?;
                messages.start_breakdown_repair(&opened);
                Ok(())
            };
            if let Err(error) = opening.await {
                failed(parts, &error);
            }
        };
        run(&project, Box::pin(work));
        Ok(())
    }

    /// `openProjectByPath`, which `PROJECT_OPEN_BY_PATH` and the app's start call: opens the project of a folder, and
    /// makes one where there is none.
    ///
    /// # Errors
    /// A refusal when the folder is gone or cannot become a project. Otherwise why a database failed.
    pub async fn open_by_path(
        &self,
        project_path: &str,
        overrides: Option<&ProjectOpenByPathOverrides>,
    ) -> Result<Project, Failure> {
        let parts = &self.parts;
        let folder = parts.platform.resolve(&[project_path]);
        parts.deletions.settle(&folder).await;
        let found = find_project_at_path(&parts.rows.list()?, &folder, parts.platform).cloned();
        let (project, is_new) = match found {
            Some(project) => {
                if !parts.files.exists(&folder) {
                    let why = format!("{PROJECT_PATH_MISSING_PREFIX}{folder}");
                    return Err(RefusalError::new(why).into());
                }
                (project, false)
            }
            None => (
                parts.creation.register_local(&folder, overrides).await?,
                true,
            ),
        };
        let is_warm = parts.opened.is_recovered(&project.id);
        parts.show(&project)?;
        parts.mcp.sync(&project.id, &project.path);
        parts.start_schedules(&project);
        if !is_new {
            parts.schedule_board_snapshot(&project);
        }
        if is_warm {
            parts.schedule_issue_titles(&project);
            return Ok(project);
        }
        parts.opened.add_recovered(&project.id);
        parts.open_database(&project.id)?;
        parts.terminals.claim(&project.id);
        let (messages, opened) = (self.clone(), project.clone());
        let opening = run_with_project_log(log_of(&project), || self.cold_open(&project, false));
        let work = async move {
            match opening.await {
                Ok(()) => messages.start_breakdown_repair(&opened),
                Err(error) => messages.parts.cold_open_failed(&error),
            }
        };
        parts
            .started
            .run_boot_work(Box::pin(with_project_log(log_of(&project), work)));
        Ok(project)
    }
}
