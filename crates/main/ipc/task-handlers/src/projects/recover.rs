//! Projects that come back without being opened: after the app started, a host connected or the terminals' host was
//! lost.

use std::collections::HashSet;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, join_all};
use indexmap::IndexMap;
use kangentic_db_repositories::SessionRepository;
use kangentic_diagnostics::lag::event_loop_lag::time_sync_work;
use kangentic_diagnostics::logs::project_log::with_project_log;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_ipc_task_lifecycle::messages::owed_message_delivery::OwedDelivery;
use kangentic_ipc_task_lifecycle::projects::recovery_report::RecoveryPass;
use kangentic_shared_domain::js;
use kangentic_shared_types::{ConversationExpiredNotice, LaunchStartPath, Project};
use kangentic_transition_engine_session_startup::{
    LostSessionScope, MessagesOwed, OwedPromptReplay,
};

use super::open::log_of;
use super::{
    FirstAgentStarter, HostSnapshots, ProjectAutoSpawn, ProjectHosts, ProjectMessages,
    ProjectResume, ResumeListener, Standing, host_of,
};
use crate::app::Failure;

/// The sessions that ended, by project.
pub type SessionsByProject = IndexMap<String, HashSet<String>>;

impl ResumeListener for ProjectMessages {
    fn conversation_expired(&self, notice: ConversationExpiredNotice) {
        self.parts.passes.conversation_expired(notice);
    }

    fn owed_prompt_replayed(&self, replay: &OwedPromptReplay) {
        let OwedPromptReplay {
            project_id,
            task_id,
            session_id,
            prompt,
        } = replay;
        self.parts
            .held
            .ride_replay(project_id, task_id, session_id, prompt);
    }

    fn messages_owed(&self, owed: MessagesOwed) -> Result<(), Failure> {
        let parts = &self.parts;
        let agent = {
            let repos = parts.repos.of(Some(&owed.project_id))?;
            let task = repos.tasks().get_by_id(&owed.task_id)?;
            task.and_then(|task| task.agent)
        };
        let verifier = parts
            .verifiers
            .for_agent(&owed.project_id, agent.as_deref(), &owed.task_id);
        parts.owed.deliver(OwedDelivery {
            project_id: owed.project_id,
            task_id: owed.task_id,
            session_id: owed.session_id,
            messages: owed.messages,
            verifier,
        })
    }
}

/// `snapshotWhenConnected`
fn snapshots_of(hosts: Rc<dyn ProjectHosts>) -> HostSnapshots {
    Rc::new(move |host_id| {
        if hosts.is_connected(host_id) {
            hosts.snapshot(host_id)
        } else {
            Box::pin(async { Err(RefusalError::new("the host is not connected").into()) })
        }
    })
}

impl ProjectMessages {
    /// `recoveryOptions`. The profiles are read when the sessions resume.
    pub(super) fn recovery(
        &self,
        project: &Project,
        only_session_ids: Option<HashSet<String>>,
    ) -> ProjectResume {
        ProjectResume {
            profiles: Vec::new(),
            only_session_ids,
            resume_regardless: false,
            board_default_base_branch: self.parts.board.default_base_branch(&project.path),
            snapshots: self.parts.hosts.clone().map(snapshots_of),
            told: Rc::new(self.clone()),
        }
    }

    /// `resumeProjectSessions`
    pub(super) async fn resume_sessions(
        &self,
        project: &Project,
        resume: ProjectResume,
    ) -> Result<(), Failure> {
        let resume = ProjectResume {
            profiles: self.parts.board.profiles(&project.path)?,
            ..resume
        };
        self.parts.passes.resume_suspended(project, resume).await
    }

    /// `firstAgentStarter`
    pub(super) fn first_agent_starter(&self, project_id: &str) -> FirstAgentStarter {
        let (parts, project_id) = (self.parts.clone(), project_id.to_owned());
        Rc::new(move |agent| {
            let start_path = LaunchStartPath::StartupRecovery;
            parts
                .passes
                .start_first_agent(&project_id, agent, start_path)
        })
    }

    /// `recoverRemoteProjectsOnHost`: a host connected for the first time since the app started.
    pub async fn recover_on_host(&self, host_id: &str) {
        if let Err(error) = self.recover_projects_on(host_id).await {
            tracing::error!(
                "[remote] recovering the projects on a host that connected failed: {error}"
            );
            self.parts.report_pass(RecoveryPass::RemoteProjects, &error);
        }
    }

    async fn recover_projects_on(&self, host_id: &str) -> Result<(), Failure> {
        let parts = &self.parts;
        if self.is_reveal_pending(host_id)? {
            return self.start_revealed(host_id).await;
        }
        let mut projects = parts.rows.list()?;
        projects.retain(|project| {
            host_of(project) == Some(host_id) && parts.opened.is_recovered(&project.id)
        });
        for project in &projects {
            let recovering = with_project_log(log_of(project), self.recover_connected(project));
            if let Err(error) = recovering.await {
                tracing::error!(
                    "[remote] Recovery for {} after its host connected failed: {error}",
                    project.name
                );
                parts.report_pass(RecoveryPass::HostConnected, &error);
            }
        }
        self.end_unowned(host_id).await;
        Ok(())
    }

    async fn recover_connected(&self, project: &Project) -> Result<(), Failure> {
        let parts = &self.parts;
        parts.open_database(&project.id)?;
        if let Standing::Foreign { .. } = self.verify_ownership(project).await? {
            return Ok(());
        }
        let resume = self.recovery(project, None);
        self.resume_sessions(project, resume).await?;
        parts.hosted_terminals.recover(project).await?;
        self.start_agents(project).await
    }

    /// `recoverRemoteCommandTerminalsOnHost`: a host connected again.
    ///
    /// # Errors
    /// When the projects cannot be read. One whose terminals fail is reported, and the others go on.
    pub async fn recover_terminals_on_host(&self, host_id: &str) -> Result<(), Failure> {
        let parts = &self.parts;
        for project in parts.rows.on_host(host_id)? {
            if !parts.opened.is_recovered(&project.id) {
                continue;
            }
            let recovering = async {
                if parts.hosted_terminals.list(&project.id)?.is_empty() {
                    return Ok(());
                }
                parts.open_database(&project.id)?;
                if let Standing::Foreign { .. } = self.verify_ownership(&project).await? {
                    return Ok(());
                }
                parts.hosted_terminals.recover(&project).await
            };
            if let Err(error) = recovering.await {
                parts.report_pass(RecoveryPass::HostConnected, &error);
            }
        }
        Ok(())
    }

    /// The sessions on a host that a row still names, and the host's projects.
    fn owned_on(&self, host_id: &str) -> Result<(HashSet<String>, HashSet<String>), Failure> {
        let parts = &self.parts;
        let projects = parts.rows.on_host(host_id)?;
        let mut keep = HashSet::new();
        for project in &projects {
            {
                let Some(database) = parts.repos.databases.existing(&project.id)? else {
                    continue;
                };
                let sessions = SessionRepository::new(&database, &*parts.repos.stamps);
                keep.extend(
                    sessions
                        .get_running_remote()?
                        .into_iter()
                        .map(|record| record.id),
                );
            }
            let terminals = parts.hosted_terminals.list(&project.id)?.into_iter();
            let here = terminals.filter(|terminal| terminal.host_id == host_id);
            keep.extend(here.map(|terminal| terminal.session_id));
        }
        Ok((
            projects.into_iter().map(|project| project.id).collect(),
            keep,
        ))
    }

    /// `endUnownedHostSessions`: ends the agents on a host that no project of this app knows. It begins with this call.
    fn end_unowned(&self, host_id: &str) -> LocalBoxFuture<'static, ()> {
        let nothing = Box::pin(std::future::ready(()));
        let Some(hosts) = &self.parts.hosts else {
            return nothing;
        };
        let Some(mark) = self.in_flight.sweeping.mark(host_id) else {
            return nothing;
        };
        let ending = self
            .owned_on(host_id)
            .map(|(project_ids, keep)| hosts.end_sessions_left_running(host_id, project_ids, keep));
        let host = js::first_units(host_id, 8).to_owned();
        Box::pin(async move {
            let _sweeping = mark;
            let ended = match ending {
                Ok(ending) => ending.await,
                Err(error) => Err(error),
            };
            match ended {
                Ok(0) => {}
                Ok(ended) => {
                    tracing::info!(
                        "[remote] ended {ended} agent(s) on host {host} that nothing owned"
                    );
                }
                Err(error) => {
                    tracing::warn!(
                        "[remote] could not check host {host} for agents nothing owns: {error}"
                    );
                }
            }
        })
    }

    /// [`end_unowned`](Self::end_unowned) with `onlyIfConnected`.
    pub(super) fn end_unowned_when_connected(&self, host_id: &str) -> LocalBoxFuture<'static, ()> {
        let hosts = self.parts.hosts.as_ref();
        if hosts.is_some_and(|hosts| hosts.is_connected(host_id)) {
            self.end_unowned(host_id)
        } else {
            Box::pin(std::future::ready(()))
        }
    }

    /// `recoverSessionsAfterPtyHostLoss`: starts again what ended with the process that ran the terminals. `restore`
    /// is `restoreLostCommandTerminals`, and gets what that loss took down in each project.
    ///
    /// # Errors
    /// When the projects cannot be read, or `restore` fails. A project that fails is reported, and the others go on.
    pub async fn recover_after_host_loss<Lost>(
        &self,
        lost_sessions: &SessionsByProject,
        lost_terminals: IndexMap<String, Vec<Lost>>,
        restore: impl AsyncFn(&str, Vec<Lost>) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let recovered = self.recover_lost_tasks(lost_sessions).await;
        for (project_id, lost) in lost_terminals {
            restore(&project_id, lost).await?;
        }
        recovered
    }

    async fn recover_lost_tasks(&self, lost_sessions: &SessionsByProject) -> Result<(), Failure> {
        let parts = &self.parts;
        for (project_id, lost_session_ids) in lost_sessions {
            if parts.app.is_shutting_down() {
                return Ok(());
            }
            let Some(project) = parts.rows.get(project_id)? else {
                continue;
            };
            if !parts.files.exists(&project.path) {
                continue;
            }
            let sessions = parts.sessions.list().into_iter();
            let lost = sessions.filter(|session| lost_session_ids.contains(&session.id));
            let lost_scope = LostSessionScope {
                task_ids: lost
                    .map(|session| session.task_id)
                    .filter(|task_id| !task_id.is_empty())
                    .collect(),
                lost_session_ids: lost_session_ids.clone(),
            };
            let recovering = async {
                let profiles = parts.board.profiles(&project.path)?;
                let resume = ProjectResume {
                    profiles: profiles.clone(),
                    ..self.recovery(&project, Some(lost_session_ids.clone()))
                };
                parts.passes.resume_suspended(&project, resume).await?;
                let spawn = ProjectAutoSpawn {
                    profiles,
                    lost_scope: Some(lost_scope),
                    start_first_agent: None,
                };
                parts.passes.auto_spawn(&project, spawn).await
            };
            if let Err(error) = with_project_log(log_of(&project), recovering).await {
                tracing::error!(
                    "[pty-host] recovering sessions in project {project_id} after the host restarted failed: {error}"
                );
                parts.report_pass(RecoveryPass::PtyHostLoss, &error);
            }
        }
        Ok(())
    }

    /// `resumeSessionsAfterProgramUpdate`: goes on with the agents that ended for an update of the program on their
    /// host, also those that a pause holds.
    ///
    /// # Errors
    /// The first failure, once every project had its turn. When the projects cannot be read, at once.
    pub async fn resume_after_program_update(
        &self,
        sessions: &SessionsByProject,
    ) -> Result<(), Failure> {
        let parts = &self.parts;
        let mut first_failure = None;
        for (project_id, session_ids) in sessions {
            if parts.app.is_shutting_down() {
                // Kept from the original: an earlier failure is not told then.
                return Ok(());
            }
            let Some(project) = parts.rows.get(project_id)? else {
                continue;
            };
            let resuming = async {
                let resume = ProjectResume {
                    resume_regardless: true,
                    ..self.recovery(&project, Some(session_ids.clone()))
                };
                self.resume_sessions(&project, resume).await
            };
            if let Err(error) = with_project_log(log_of(&project), resuming).await {
                tracing::error!(
                    "[remote] resuming the agents of project {} after the host program's update failed: {error}",
                    js::first_units(&project.id, 8)
                );
                first_failure.get_or_insert(error);
            }
        }
        first_failure.map_or(Ok(()), Err)
    }

    /// `activateProject`: brings a project back that is not shown.
    async fn activate(&self, project: &Project) -> Result<(), Failure> {
        let parts = &self.parts;
        if parts.app.is_shutting_down() {
            return Ok(());
        }
        let databases = &parts.repos.databases;
        if !parts.files.exists(&project.path) {
            tracing::warn!(
                "[PROJECT_OPEN] Skipping activation, path missing: {}",
                project.path
            );
            time_sync_work("project:activate-open-db", || {
                databases.existing(&project.id).map(drop)
            })?;
            return Ok(());
        }
        parts.started.ensure_local_ignores(&project.path).await;
        time_sync_work("project:activate-open-db", || {
            parts.open_database(&project.id)
        })?;
        parts.terminals.claim(&project.id);
        self.cold_open(project, true).await?;
        parts.opened.add_recovered(&project.id);
        self.start_breakdown_repair(project);
        Ok(())
    }

    /// `activateProjects`: brings them all back at once. One that fails is reported.
    pub async fn activate_projects(&self, projects: &[Project]) {
        let activations = projects
            .iter()
            .map(|project| with_project_log(log_of(project), self.activate(project)));
        let activated = join_all(activations).await;
        for (project, activated) in projects.iter().zip(activated) {
            if let Err(error) = activated {
                tracing::error!(
                    "[PROJECT_OPEN] Failed to activate project {}: {error}",
                    project.name
                );
                self.parts
                    .report_pass(RecoveryPass::ActivateProject, &error);
            }
        }
    }

    /// `activateAllProjects`: every project but the one that is shown.
    ///
    /// # Errors
    /// When the projects or the hosts cannot be read.
    pub async fn activate_all(&self) -> Result<(), Failure> {
        let parts = &self.parts;
        if parts.app.is_shutting_down() {
            return Ok(());
        }
        let shown = parts.shown.id();
        let mut others = Vec::new();
        for project in parts.rows.list()? {
            if shown.as_deref() == Some(project.id.as_str()) {
                continue;
            }
            if let Some(host_id) = host_of(&project)
                && self.is_reveal_pending(host_id)?
            {
                continue;
            }
            others.push(project);
        }
        self.activate_projects(&others).await;
        Ok(())
    }

    /// `isRevealPending`: the host was added again, and its projects did not start since.
    fn is_reveal_pending(&self, host_id: &str) -> Result<bool, Failure> {
        let hosts = self.parts.hosts.as_ref();
        hosts.map_or(Ok(false), |hosts| hosts.is_reveal_pending(host_id))
    }

    /// `revealHostProjects`: a removed host was added again. Until it is connected, its projects wait.
    ///
    /// # Errors
    /// When the hosts or the projects cannot be read or written.
    pub async fn reveal_on_host(&self, host_id: &str) -> Result<(), Failure> {
        let hosts = self.parts.hosts.as_ref();
        if hosts.is_some_and(|hosts| hosts.is_connected(host_id)) {
            self.start_revealed(host_id).await?;
        }
        Ok(())
    }

    /// `startRevealedProjects`
    async fn start_revealed(&self, host_id: &str) -> Result<(), Failure> {
        let parts = &self.parts;
        let Some(hosts) = &parts.hosts else {
            return Ok(());
        };
        if !hosts.is_reveal_pending(host_id)? {
            return Ok(());
        }
        let Some(revealing) = self.in_flight.revealing.mark(host_id) else {
            return Ok(());
        };
        let projects = match parts.rows.on_host(host_id) {
            Ok(projects) => projects,
            Err(error) => {
                // Kept from the original: the host stays marked, so its projects do not start until the app does.
                std::mem::forget(revealing);
                return Err(error.into());
            }
        };
        let project_ids = projects.iter().map(|project| project.id.clone()).collect();
        let ended = hosts
            .end_sessions_left_running(host_id, project_ids, HashSet::new())
            .await;
        if let Err(error) = ended {
            tracing::warn!(
                "[remote] waiting for host {} before starting its projects again: {error}",
                js::first_units(host_id, 8)
            );
            hosts.expect_first_connect(host_id);
            return Ok(());
        }
        drop(revealing);
        hosts.clear_reveal_pending(host_id)?;
        self.activate_projects(&projects).await;
        Ok(())
    }
}
