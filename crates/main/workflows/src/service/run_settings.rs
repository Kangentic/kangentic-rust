//! The agent, model, branch and worktree a planned task asks for.

use kangentic_db_repositories::{
    ExclusiveFields, RequestedExclusiveFields, apply_profile_exclusivity,
};
use kangentic_shared_domain::git::is_valid_git_branch_name;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::{default_run_settings, permission_modes, todo_column};
use kangentic_shared_types::{
    Number, PermissionMode, TaskCreateInput, TaskRunMode, WorkflowTaskRunSettings,
};
use serde_json::{Map, Value};

use super::lanes::PlannedPlace;
use super::plan::PlannedTaskInput;
use crate::error::{Result, WorkflowError};
use crate::service::service_app::PlannedOverrides;
use crate::workflows::Workflows;

const RUN_MODES: [TaskRunMode; 2] = [TaskRunMode::ColumnSettings, TaskRunMode::AgentOverride];

/// Which run settings a change sets: `Partial<WorkflowTaskRunSettings>`. An outer `None` leaves a setting as it
/// is, and an inner one clears it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunSettingsChange {
    pub base_branch: Option<Option<String>>,
    pub use_worktree: Option<Option<Number>>,
    pub run_mode: Option<TaskRunMode>,
    pub profile_id: Option<Option<String>>,
    pub agent_override: Option<Option<String>>,
    pub model_override: Option<Option<String>>,
    pub effort_override: Option<Option<String>>,
    pub permission_mode: Option<Option<PermissionMode>>,
}

/// `mergeRunSettings`: the last one chosen of a profile and the task's own settings counts.
#[must_use]
pub fn merge_run_settings(
    current: &WorkflowTaskRunSettings,
    requested: RunSettingsChange,
) -> WorkflowTaskRunSettings {
    let is_set = |field: &Option<Option<String>>| matches!(field, Some(Some(_)));
    let own_settings = [
        &requested.agent_override,
        &requested.model_override,
        &requested.effort_override,
    ];
    let sets = RequestedExclusiveFields {
        sets_profile: is_set(&requested.profile_id),
        sets_own_setting: own_settings.into_iter().any(is_set)
            || matches!(requested.permission_mode, Some(Some(_))),
        run_mode: requested.run_mode,
    };
    let current = current.clone();
    let next = ExclusiveFields {
        agent_override: requested.agent_override.unwrap_or(current.agent_override),
        model_override: requested.model_override.unwrap_or(current.model_override),
        effort_override: requested.effort_override.unwrap_or(current.effort_override),
        permission_mode: requested
            .permission_mode
            .map_or(current.permission_mode, |mode| mode.map(Into::into)),
        profile_id: requested.profile_id.unwrap_or(current.profile_id),
        run_mode: requested.run_mode.map_or(current.run_mode, Into::into),
    };
    let next = apply_profile_exclusivity(next, sets);
    WorkflowTaskRunSettings {
        base_branch: requested.base_branch.unwrap_or(current.base_branch),
        use_worktree: requested.use_worktree.unwrap_or(current.use_worktree),
        run_mode: next.run_mode,
        profile_id: next.profile_id,
        agent_override: next.agent_override,
        model_override: next.model_override,
        effort_override: next.effort_override,
        permission_mode: next.permission_mode,
    }
}

/// `runSettingsCreateInput`: a new task with these settings, and nothing else that a caller can choose.
#[must_use]
pub fn run_settings_create_input(
    settings: WorkflowTaskRunSettings,
    title: String,
    description: String,
    swimlane_id: String,
) -> TaskCreateInput {
    TaskCreateInput {
        title,
        description,
        swimlane_id,
        base_branch: settings.base_branch.filter(|branch| !branch.is_empty()),
        use_worktree: Some(
            settings
                .use_worktree
                .map(|use_worktree| use_worktree == 1.0),
        ),
        run_mode: Some(settings.run_mode),
        profile_id: Some(settings.profile_id),
        agent_override: Some(settings.agent_override),
        model_override: Some(settings.model_override),
        effort_override: Some(settings.effort_override),
        permission_mode: Some(settings.permission_mode),
        labels: None,
        priority: None,
        external_id: None,
        external_source: None,
        external_repository: None,
        external_url: None,
        issue_links: None,
        custom_branch_name: None,
        auto_command: None,
        automations_disabled: None,
        pending_attachments: None,
        artifacts: None,
        artifact_source: None,
        dismissed_artifacts: None,
        created_at: None,
        workflow: None,
    }
}

/// `settingText`: `None` for a blank text.
fn setting_text(value: Option<&str>) -> Option<String> {
    let text = js::trim(value?);
    (!text.is_empty()).then(|| text.to_owned())
}

fn run_mode_list() -> String {
    RUN_MODES.map(TaskRunMode::as_str).join(", ")
}

fn permission_mode_list() -> String {
    permission_modes().map(PermissionMode::as_str).join(", ")
}

fn require_branch_name(branch: Option<&str>, prefix: &str) -> Result<()> {
    match branch {
        Some(branch) if !is_valid_git_branch_name(branch) => Err(WorkflowError::request(format!(
            "{prefix}baseBranch \"{branch}\" is not a valid git branch name."
        ))),
        _ => Ok(()),
    }
}

impl Workflows {
    fn require_registered_agent(&self, agent: Option<&str>, prefix: &str) -> Result<()> {
        let agents = &self.app.planned_agents;
        match agent {
            Some(agent) if !agents.is_registered(agent) => Err(WorkflowError::request(format!(
                "{prefix}agentOverride \"{agent}\" is not a registered agent. Valid values: {}.",
                agents.names().join(", ")
            ))),
            _ => Ok(()),
        }
    }

    /// `resolvePlannedProfile`: the id of the profile an agent named.
    fn planned_profile(&self, project_id: &str, selector: &str, prefix: &str) -> Result<String> {
        let profiles = self.board_profiles_of(project_id);
        if let Some(profile) = self.app.selectors.profile(&profiles, selector) {
            return Ok(profile.id.clone());
        }
        let names: Vec<&str> = profiles
            .iter()
            .map(|profile| profile.name.as_str())
            .collect();
        let names = Some(names.join(", ")).filter(|names| !names.is_empty());
        Err(WorkflowError::request(format!(
            "{prefix}no Board Profile matches \"{selector}\" on that task's board. Its profiles: {}. Omit \
             profile to use Default (every column uses its own settings).",
            names.as_deref().unwrap_or("(none defined)")
        )))
    }

    /// `resolvePlannedRunSettings`
    pub(super) fn planned_task_run_settings(
        &self,
        project_id: &str,
        entry: &PlannedTaskInput,
        prefix: &str,
    ) -> Result<WorkflowTaskRunSettings> {
        let agent_override = setting_text(entry.agent_override.as_deref());
        let model_override = setting_text(entry.model_override.as_deref());
        let effort_override = setting_text(entry.effort_override.as_deref());
        let profile = setting_text(entry.profile.as_deref());
        let known_run_mode =
            |mode: &str| RUN_MODES.into_iter().find(|known| known.as_str() == mode);
        let run_mode = match &entry.run_mode {
            Some(mode) => Some(known_run_mode(mode.as_str()).ok_or_else(|| {
                WorkflowError::request(format!(
                    "{prefix}runMode \"{mode}\" is not valid. Valid values: {}.",
                    run_mode_list()
                ))
            })?),
            None => None,
        };
        let permission_mode = match &entry.permission_mode {
            Some(mode) => Some(mode.known().ok_or_else(|| {
                WorkflowError::request(format!(
                    "{prefix}permissionMode \"{mode}\" is not valid. Valid values: {}.",
                    permission_mode_list()
                ))
            })?),
            None => None,
        };
        let is_pinned = agent_override.is_some()
            || model_override.is_some()
            || effort_override.is_some()
            || permission_mode.is_some();
        if profile.is_some() && (is_pinned || run_mode == Some(TaskRunMode::AgentOverride)) {
            return Err(WorkflowError::request(format!(
                "{prefix}pass either profile (Column Settings, which change per column as the task moves) or \
                 the agentOverride, modelOverride, effortOverride and permissionMode pins (Agent Override, one \
                 set for the whole task), not both."
            )));
        }
        if run_mode == Some(TaskRunMode::ColumnSettings) && is_pinned {
            return Err(WorkflowError::request(format!(
                "{prefix}the agentOverride, modelOverride, effortOverride and permissionMode pins mean runMode \
                 \"agent_override\". Drop runMode \"column_settings\", or drop the pins."
            )));
        }
        self.require_registered_agent(agent_override.as_deref(), prefix)?;
        let base_branch = setting_text(entry.base_branch.as_deref());
        require_branch_name(base_branch.as_deref(), prefix)?;
        let profile = profile.map(|selector| self.planned_profile(project_id, &selector, prefix));
        let requested = RunSettingsChange {
            base_branch: Some(base_branch),
            use_worktree: Some(
                entry
                    .use_worktree
                    .map(|wanted| Number::new(f64::from(wanted))),
            ),
            run_mode,
            profile_id: Some(profile.transpose()?),
            agent_override: Some(agent_override),
            model_override: Some(model_override),
            effort_override: Some(effort_override),
            permission_mode: Some(permission_mode),
        };
        Ok(merge_run_settings(&default_run_settings(), requested))
    }

    /// `parseRunSettingsInput`: a change of run settings as a screen or a phone sends it.
    ///
    /// # Errors
    /// Why a setting is not valid.
    pub fn parse_run_settings(&self, input: &Map<String, Value>) -> Result<RunSettingsChange> {
        let text = |field: &str| match input.get(field) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(Value::String(text)) => Ok(Some(setting_text(Some(text)))),
            Some(_) => Err(WorkflowError::request(format!("{field} must be text."))),
        };
        let base_branch = text("base_branch")?;
        let profile_id = text("profile_id")?;
        let agent_override = text("agent_override")?;
        let model_override = text("model_override")?;
        let effort_override = text("effort_override")?;
        let use_worktree = match input.get("use_worktree") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => {
                let number = value.as_f64().map(Number::new);
                let number = number.filter(|number| *number == 0.0 || *number == 1.0);
                Some(Some(number.ok_or_else(|| {
                    WorkflowError::request("use_worktree must be 1, 0 or null.")
                })?))
            }
        };
        let run_mode = match input.get("run_mode") {
            None => None,
            Some(value) => {
                let mut known = RUN_MODES.into_iter();
                let mode = known.find(|mode| value.as_str() == Some(mode.as_str()));
                Some(mode.ok_or_else(|| {
                    WorkflowError::request(format!("run_mode must be one of: {}.", run_mode_list()))
                })?)
            }
        };
        let permission_mode = match input.get("permission_mode") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(value) => {
                let mut known = permission_modes().into_iter();
                let mode = known.find(|mode| value.as_str() == Some(mode.as_str()));
                Some(Some(mode.ok_or_else(|| {
                    let modes = permission_mode_list();
                    WorkflowError::request(format!("permission_mode must be one of: {modes}."))
                })?))
            }
        };
        self.require_registered_agent(agent_override.as_ref().and_then(Option::as_deref), "")?;
        require_branch_name(base_branch.as_ref().and_then(Option::as_deref), "")?;
        Ok(RunSettingsChange {
            base_branch,
            use_worktree,
            run_mode,
            profile_id,
            agent_override,
            model_override,
            effort_override,
            permission_mode,
        })
    }

    /// `checkPlannedModels`
    ///
    /// # Errors
    /// Why an agent does not take the model or the effort of a task.
    pub async fn check_planned_models(
        &self,
        home_project_id: &str,
        tasks: &[PlannedTaskInput],
    ) -> Result<()> {
        for (index, entry) in tasks.iter().enumerate() {
            let key = entry.key.as_deref().filter(|key| !key.is_empty());
            let key = key.map(|key| format!(" (\"{key}\")")).unwrap_or_default();
            self.check_planned_model(home_project_id, entry, &format!("Task {}{key}", index + 1))
                .await?;
        }
        Ok(())
    }

    /// `checkPlannedModel`
    ///
    /// # Errors
    /// See [`check_planned_models`](Self::check_planned_models).
    pub async fn check_planned_model(
        &self,
        home_project_id: &str,
        entry: &PlannedTaskInput,
        label: &str,
    ) -> Result<()> {
        let model = setting_text(entry.model_override.as_deref());
        let effort = setting_text(entry.effort_override.as_deref());
        if model.is_none() && effort.is_none() {
            return Ok(());
        }
        let project_id = self.resolve_project_id(home_project_id, entry.project.as_deref())?;
        let settings = self.app.settings.global();
        let agent = setting_text(entry.agent_override.as_deref());
        let place = PlannedPlace {
            board_id: entry
                .board_id
                .as_deref()
                .filter(|board_id| !board_id.is_empty()),
            existing_task_id: None,
        };
        let columns = self.columns_of_planned(&project_id, place);
        let project = self.app.projects.get(&project_id)?;
        let rejection = self.app.planned_agents.rejection(PlannedOverrides {
            agent: agent.as_deref(),
            model: model.as_deref(),
            effort: effort.as_deref(),
            column_agent: todo_column(&columns).and_then(|column| column.agent_override.as_deref()),
            project_agent: project
                .as_ref()
                .map(|project| project.default_agent.as_str()),
            cli_paths: &settings.agent.cli_paths,
            discovered_models: &settings.discovered_models_by_agent,
        });
        match rejection.await {
            Some(rejection) if !rejection.is_empty() => {
                Err(WorkflowError::request(format!("{label}: {rejection}")))
            }
            _ => Ok(()),
        }
    }

    /// `requireProfileOnBoard`
    pub(crate) fn require_profile_on_board(
        &self,
        project_id: &str,
        profile_id: Option<&str>,
    ) -> Result<()> {
        let Some(profile_id) = profile_id.filter(|profile_id| !profile_id.is_empty()) else {
            return Ok(());
        };
        let profiles = self.board_profiles_of(project_id);
        if profiles.iter().any(|profile| profile.id == profile_id) {
            return Ok(());
        }
        let project = self.app.projects.get(project_id)?;
        // The original says "on the that board" for a project it no longer has.
        let name = project.map_or_else(|| "that".to_owned(), |project| project.name);
        Err(WorkflowError::request(format!(
            "That profile is not on the {name} board. Choose one of its profiles, or Default."
        )))
    }
}
