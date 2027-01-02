//! `register-project.ts`: adds a repository folder as a project for an agent, without opening it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::files::{EntryKind, Files, is_not_found};
use kangentic_agent_common::platform::Platform;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_config::config::{
    BoardApplied, BoardContentApplied, HostTeamProblem, LOCAL_FILE, TEAM_FILE, Values,
    atomic_write_json,
};
use kangentic_config::disk::Disk;
use kangentic_config::outside::caught_error;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{BoardRepository, SwimlaneRepository};
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_remote_hosts::git::remote_board_config::{
    HOST_TEAM_FILE_MAX_BYTES, HostTeamSnapshot, classify_host_team_read, host_team_file_path,
};
use kangentic_remote_link::protocol::messages::ReadFileResult;
use kangentic_shared_domain::git::is_worktree_path;
use kangentic_shared_domain::js::{is_space, trim};
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_types::{
    Project, ProjectGroup, ProjectRemote, SshHost, SshRemoteFolderProbe, ValueLocation,
};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::error::ToolError;
use crate::reports::ToolReports;
use crate::request::left_panel::{LeftPanel, require_group};
use crate::request::project_resolver::ToolApp;

const GIT_READ_TIMEOUT: Duration = Duration::from_secs(15);

const COMMAND: &str = "register_project";

/// The folder an agent wants as a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterProjectInput {
    pub path: String,
    pub name: Option<String>,
    pub base_branch: Option<String>,
    /// The id or the name of the SSH host the folder is on.
    pub host: Option<String>,
    /// The id or the name of the left panel's group to put it in.
    pub group: Option<String>,
}

/// Where the base branch of a new project comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseBranchSource {
    Argument,
    TeamFile,
    CheckedOutBranch,
    Default,
}

impl BaseBranchSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Argument => "argument",
            Self::TeamFile => "kangentic.json",
            Self::CheckedOutBranch => "checked-out branch",
            Self::Default => "default",
        }
    }
}

impl Serialize for BaseBranchSource {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// Where the columns of a new project come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BoardSource {
    #[serde(rename = "kangentic.json")]
    TeamFile,
    #[serde(rename = "default columns")]
    DefaultColumns,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegisteredBoard {
    pub source: BoardSource,
    /// Those of the home board.
    pub columns: Vec<String>,
    pub warnings: Vec<String>,
    /// The name of each board, when `kangentic.json` sets up several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub names: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisteredBaseBranch {
    pub effective: String,
    pub source: BaseBranchSource,
    /// The branch `kangentic.json` names, when the agent chose another.
    pub overrode_team_file: Option<String>,
    pub warnings: Vec<String>,
}

/// The host a new project is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredHost {
    pub id: String,
    pub name: String,
    /// The folder on this computer that stands for the one on the host.
    pub shell_folder: String,
}

/// A project that was added.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterProjectOutcome {
    pub project: Project,
    /// Where the project's agents find it.
    pub agent_path: String,
    pub location: ValueLocation,
    pub host: Option<RegisteredHost>,
    pub board: RegisteredBoard,
    pub base_branch: RegisteredBaseBranch,
    pub group: Option<GroupOfNewProject>,
}

/// What became of the group a registration named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupOfNewProject {
    In(String),
    /// Somebody deleted it meanwhile.
    Gone(String),
}

/// The SSH hosts a project can be on.
pub trait RegistrationHosts: Send + Sync {
    /// # Errors
    /// When the hosts cannot be read.
    fn list(&self) -> Result<Vec<SshHost>, ToolError>;

    /// A host by its id, a removed one included.
    ///
    /// # Errors
    /// When the hosts cannot be read.
    fn by_id(&self, host_id: &str) -> Result<Option<SshHost>, ToolError>;

    /// `probeRemoteFolder`
    fn probe<'a>(
        &'a self,
        host_id: &'a str,
        folder: &'a str,
    ) -> BoxFuture<'a, Result<SshRemoteFolderProbe, ToolError>>;

    /// The file, up to `max_bytes` of it.
    fn read_file<'a>(
        &'a self,
        host_id: &'a str,
        path: &'a str,
        max_bytes: usize,
    ) -> BoxFuture<'a, Result<ReadFileResult, ToolError>>;
}

/// What a registration does in the app. What it decides is in [`Registrations`].
pub trait RegistrationApp: ToolApp + LeftPanel {
    /// `getById`: a project the user sees.
    ///
    /// # Errors
    /// When the projects cannot be read.
    fn project(&self, project_id: &str) -> Result<Option<Project>, ToolError>;

    /// Every project, those of a removed host included.
    ///
    /// # Errors
    /// When the projects cannot be read.
    fn projects_with_hidden(&self) -> Result<Vec<Project>, ToolError>;

    /// # Errors
    /// When the projects cannot be read.
    fn projects_on_host(&self, host_id: &str) -> Result<Vec<Project>, ToolError>;

    /// `None` when the app has no remote projects.
    fn hosts(&self) -> Option<Arc<dyn RegistrationHosts>>;

    /// `isGitRepo`: whether the folder holds a `.git`.
    fn is_git_repo<'a>(&'a self, folder: &'a str) -> BoxFuture<'a, bool>;

    /// What a git command prints, or `None` when it fails. A folder that stands for one on a host is asked
    /// there.
    fn git_output<'a>(
        &'a self,
        folder: &'a str,
        arguments: &'a [&'a str],
        timeout: Duration,
    ) -> BoxFuture<'a, Option<String>>;

    /// `registerLocalProject`
    fn create_here<'a>(
        &'a self,
        folder: &'a str,
        name: &'a str,
    ) -> BoxFuture<'a, Result<Project, ToolError>>;

    /// `createProjectFromInput`, for a folder on a host.
    fn create_on_host<'a>(
        &'a self,
        name: &'a str,
        remote: ProjectRemote,
    ) -> BoxFuture<'a, Result<Project, ToolError>>;

    /// `ensureLocalIgnores`
    fn ensure_local_ignores<'a>(&'a self, folder: &'a str) -> BoxFuture<'a, ()>;

    /// `applyConfig`, with its warnings in English.
    ///
    /// # Errors
    /// When the project's database cannot be read or written.
    fn apply_board(&self, project_id: &str, folder: &str) -> Result<BoardApplied, ToolError>;

    /// `applyConfigFromContent`
    ///
    /// # Errors
    /// When the project's database cannot be read or written.
    fn apply_board_content(
        &self,
        project_id: &str,
        content: &str,
    ) -> Result<BoardContentApplied, ToolError>;

    /// `getDefaultBaseBranchForPath`: the branch the board files of a folder name.
    fn board_base_branch(&self, folder: &str) -> Option<String>;

    /// `rememberHostTeamFile`: `None` is a host that has no such file.
    fn remember_host_team_file(&self, folder: &str, content: Option<String>);

    /// `loadProjectOverrides`
    fn project_overrides(&self, folder: &str) -> Option<Values>;

    /// `saveProjectOverrides`
    fn save_project_overrides(&self, folder: &str, overrides: Values);

    /// `projectOverridesWritten`
    fn project_overrides_written<'a>(&'a self, folder: &'a str) -> BoxFuture<'a, bool>;

    /// `syncProjectMcpConfig`
    fn sync_mcp_config(&self, project_id: &str, folder: &str);

    /// `notifyProjectListChanged`
    fn project_list_changed(&self);
}

/// An answer that says no on purpose. It is not reported.
fn already_registered(project: &Project) -> ToolError {
    ToolError::refused(format!(
        "That folder is already registered as \"{0}\" (id: {1}). Pass project: \"{0}\" to the other kangentic_* tools.",
        project.name, project.id
    ))
}

fn refuse_kangentic_worktree(folder: &str) -> Result<(), ToolError> {
    if is_worktree_path(folder) {
        return Err(ToolError::refused(format!(
            "{folder} is a Kangentic task worktree. Register the repository it belongs to instead."
        )));
    }
    Ok(())
}

fn name_for(requested: Option<&str>, folder_name: &str, folder: &str) -> Result<String, ToolError> {
    match requested.unwrap_or(folder_name) {
        "" => Err(ToolError::refused(format!(
            "{folder} has no folder name to use as the project name. Pass name."
        ))),
        name => Ok(name.to_owned()),
    }
}

fn is_plain_branch_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains("..")
        && !name.contains(|character| is_space(character) || "~^:?*[\\".contains(character))
}

/// Whether a path starts at the root of no drive in particular: one slash, and no second.
fn has_no_drive(path: &str) -> bool {
    let is_slash = |character: Option<char>| matches!(character, Some('\\' | '/'));
    let mut characters = path.chars();
    is_slash(characters.next()) && !is_slash(characters.next())
}

/// What a request asks for, once it is checked.
struct Request {
    path: String,
    name: Option<String>,
    branch: Option<String>,
}

struct ChosenBranch {
    source: BaseBranchSource,
    warnings: Vec<String>,
}

/// What the host says about its `kangentic.json`.
enum HostBoard {
    Present(String),
    Missing,
    Failed,
}

/// Adds projects, one at a time. The app has one of these, so two calls never add one folder twice.
pub struct Registrations {
    app: Arc<dyn RegistrationApp>,
    files: Arc<dyn Files>,
    disk: Arc<dyn Disk>,
    platform: Platform,
    turn: Mutex<()>,
}

impl Registrations {
    #[must_use]
    pub fn new(
        app: Arc<dyn RegistrationApp>,
        files: Arc<dyn Files>,
        disk: Arc<dyn Disk>,
        platform: Platform,
    ) -> Self {
        Self {
            app,
            files,
            disk,
            platform,
            turn: Mutex::new(()),
        }
    }

    /// `registerProjectForAgent`: adds a project, where the caller's own project is unless the request names
    /// a host.
    ///
    /// # Errors
    /// When the folder cannot become a project. The agent reads why.
    pub async fn register(
        &self,
        caller_project_id: &str,
        input: RegisterProjectInput,
        reports: &ToolReports,
    ) -> Result<RegisterProjectOutcome, ToolError> {
        let caller = self.app.project(caller_project_id)?;
        let _turn = self.turn.lock().await;
        let name = input.name.as_deref().map(trim);
        if name == Some("") {
            return Err(ToolError::refused(
                "name is empty. Omit it to use the folder's name, or pass the name the project should have."
                    .to_owned(),
            ));
        }
        let branch = input.base_branch.as_deref().map(trim);
        if branch.is_some_and(|branch| !is_plain_branch_name(branch)) {
            return Err(ToolError::refused(format!(
                "\"{}\" is not a branch name. Pass a branch such as main, or omit baseBranch.",
                input.base_branch.as_deref().unwrap_or_default()
            )));
        }
        // Refused before anything is registered, and not after.
        let group = match &input.group {
            Some(group) => Some(require_group(&self.app.groups()?, group)?.clone()),
            None => None,
        };
        let request = Request {
            name: name.map(str::to_owned),
            branch: branch.map(str::to_owned),
            path: input.path,
        };
        let mut outcome = match self.target_host(caller.as_ref(), input.host.as_deref())? {
            Some(host_id) => self.register_on_host(&host_id, &request, reports).await,
            None => self.register_here(&request, reports).await,
        }?;
        if let Some(group) = group {
            outcome.group = Some(self.put_in_group(&outcome.project.id, group)?);
        }
        Ok(outcome)
    }

    fn put_in_group(
        &self,
        project_id: &str,
        asked: ProjectGroup,
    ) -> Result<GroupOfNewProject, ToolError> {
        let groups = self.app.groups()?;
        let Some(group) = groups.into_iter().find(|group| group.id == asked.id) else {
            return Ok(GroupOfNewProject::Gone(asked.name));
        };
        self.app.set_group(project_id, Some(&group.id))?;
        self.app.project_list_changed();
        Ok(GroupOfNewProject::In(group.name))
    }

    pub(crate) const fn app(&self) -> &Arc<dyn RegistrationApp> {
        &self.app
    }

    fn target_host(
        &self,
        caller: Option<&Project>,
        selector: Option<&str>,
    ) -> Result<Option<String>, ToolError> {
        let selector = trim(selector.unwrap_or_default());
        if selector.is_empty() {
            let remote = caller.and_then(|project| project.remote.as_ref()?.as_ref());
            return Ok(remote.map(|remote| remote.host_id.clone()));
        }
        let hosts = match self.app.hosts() {
            Some(hosts) => hosts.list()?,
            None => Vec::new(),
        };
        let lower = selector.to_lowercase();
        let by_id = hosts.iter().find(|host| host.id == selector);
        let found = by_id.or_else(|| hosts.iter().find(|host| host.name.to_lowercase() == lower));
        if let Some(host) = found {
            return Ok(Some(host.id.clone()));
        }
        let known: Vec<_> = hosts
            .iter()
            .map(|host| format!("\"{}\" (id: {})", host.name, host.id))
            .collect();
        let known = if known.is_empty() {
            "(none)".to_owned()
        } else {
            known.join(", ")
        };
        Err(ToolError::refused(format!(
            "No SSH host matching \"{selector}\". Hosts: {known}. Omit host to register a folder where this project is."
        )))
    }

    /// A project is found by its name, so no second one may have it. `except_project_id` is the one that gets it.
    pub(crate) fn refuse_taken_name(
        &self,
        name: &str,
        except_project_id: Option<&str>,
    ) -> Result<(), ToolError> {
        let lower = name.to_lowercase();
        let projects = self.app.projects_with_hidden()?;
        let mut others = projects
            .iter()
            .filter(|project| Some(&*project.id) != except_project_id);
        match others.find(|project| project.name.to_lowercase() == lower) {
            Some(taken) => Err(ToolError::refused(format!(
                "A project named \"{}\" already exists (id: {}). Pass name with a different project name.",
                taken.name, taken.id
            ))),
            None => Ok(()),
        }
    }

    async fn register_here(
        &self,
        request: &Request,
        reports: &ToolReports,
    ) -> Result<RegisterProjectOutcome, ToolError> {
        let path = &request.path;
        if !self.platform.is_absolute(path) {
            return Err(ToolError::refused(format!(
                "{path} is not an absolute path. Pass the folder's full path."
            )));
        }
        if self.platform.is_windows() && has_no_drive(path) {
            return Err(ToolError::refused(format!(
                "{path} has no drive letter. Pass a Windows path such as C:\\repos\\app, or pass host for a folder on an SSH host."
            )));
        }
        let folder = self.platform.resolve(&[path]);
        let projects = self.app.projects()?;
        let mut existing = projects.iter();
        if let Some(project) =
            existing.find(|project| is_same_path(&project.path, &folder, self.platform))
        {
            return Err(already_registered(project));
        }
        match self.files.stat(&folder) {
            Ok(stat) if stat.kind == EntryKind::Directory => {}
            Ok(_) => {
                return Err(ToolError::refused(format!(
                    "{folder} is a file, not a folder."
                )));
            }
            Err(_) => {
                return Err(ToolError::refused(format!(
                    "{folder} does not exist. Create the repository first, then register it."
                )));
            }
        }
        if !self.app.is_git_repo(&folder).await {
            return Err(ToolError::refused(format!(
                "{folder} is not a git repository. Run git init there (and make a first commit), then register it."
            )));
        }
        refuse_kangentic_worktree(&folder)?;
        let name = name_for(
            request.name.as_deref(),
            self.platform.basename(&folder),
            &folder,
        )?;
        self.refuse_taken_name(&name, None)?;
        let project = self.app.create_here(&folder, &name).await?;
        let outcome = self.set_up_here(project, folder, request, reports).await;
        self.app.project_list_changed();
        outcome
    }

    async fn set_up_here(
        &self,
        project: Project,
        folder: String,
        request: &Request,
        reports: &ToolReports,
    ) -> Result<RegisterProjectOutcome, ToolError> {
        self.app.ensure_local_ignores(&folder).await;
        let mut board = BoardApplied::default();
        if self
            .files
            .exists(&self.platform.join(&[&folder, TEAM_FILE]))
        {
            board = self.app.apply_board(&project.id, &folder)?;
        }
        let team_branch = self.app.board_base_branch(&folder);
        let base_branch = self
            .settle_base_branch(&folder, request, team_branch, reports)
            .await?;
        self.app.sync_mcp_config(&project.id, &folder);
        Ok(RegisterProjectOutcome {
            board: self.registered_board(&project.id, board)?,
            base_branch,
            agent_path: folder,
            location: ValueLocation::Local,
            host: None,
            group: None,
            project,
        })
    }

    async fn register_on_host(
        &self,
        host_id: &str,
        request: &Request,
        reports: &ToolReports,
    ) -> Result<RegisterProjectOutcome, ToolError> {
        let Some(hosts) = self.app.hosts() else {
            return Err(ToolError::refused(
                "Remote projects are not available.".to_owned(),
            ));
        };
        let probe = hosts.probe(host_id, &request.path).await?;
        let host_name = hosts
            .by_id(host_id)?
            .map_or_else(|| host_id.to_owned(), |host| host.name);
        let folder = &probe.path;
        let is_there = |project: &&Project| {
            let remote = project.remote.as_ref().and_then(Option::as_ref);
            remote.is_some_and(|remote| remote.path == *folder)
        };
        if let Some(project) = self.app.projects_on_host(host_id)?.iter().find(is_there) {
            return Err(already_registered(project));
        }
        if !probe.exists {
            return Err(ToolError::refused(format!(
                "{folder} does not exist on {host_name}. Create the repository there first, then register it."
            )));
        }
        if !probe.is_git_repo {
            return Err(ToolError::refused(format!(
                "{folder} on {host_name} is not a git repository. Run git init there (and make a first commit), then register it."
            )));
        }
        refuse_kangentic_worktree(folder)?;
        let name = name_for(
            request.name.as_deref(),
            Platform::Linux.basename(folder),
            folder,
        )?;
        self.refuse_taken_name(&name, None)?;
        let mut warnings = Vec::new();
        let team_file = host_board(&*hosts, host_id, folder, &mut warnings, reports).await;
        let remote = ProjectRemote {
            host_id: host_id.to_owned(),
            path: folder.clone(),
        };
        let project = self.app.create_on_host(&name, remote).await?;
        let host = RegisteredHost {
            id: host_id.to_owned(),
            name: host_name,
            shell_folder: project.path.clone(),
        };
        let outcome = self
            .set_up_on_host(project, host, team_file, warnings, request, reports)
            .await;
        self.app.project_list_changed();
        outcome
    }

    async fn set_up_on_host(
        &self,
        project: Project,
        host: RegisteredHost,
        team_file: HostBoard,
        warnings: Vec<String>,
        request: &Request,
        reports: &ToolReports,
    ) -> Result<RegisterProjectOutcome, ToolError> {
        let mut board = BoardApplied {
            warnings,
            is_applied: false,
        };
        let mut team_branch = None;
        match team_file {
            HostBoard::Present(content) => {
                self.app
                    .remember_host_team_file(&project.path, Some(content.clone()));
                let content = self.app.apply_board_content(&project.id, &content)?;
                board.warnings.extend(content.applied.warnings);
                board.is_applied = content.applied.is_applied;
                team_branch = content.default_base_branch;
            }
            HostBoard::Missing => self.app.remember_host_team_file(&project.path, None),
            HostBoard::Failed => {}
        }
        let base_branch = self
            .settle_base_branch(&project.path, request, team_branch, reports)
            .await?;
        let remote = project.remote.as_ref().and_then(Option::as_ref);
        let paths = AgentPaths::for_project(&project.path, remote, self.platform);
        Ok(RegisterProjectOutcome {
            board: self.registered_board(&project.id, board)?,
            base_branch,
            location: paths.location(),
            agent_path: paths.project_folder,
            host: Some(host),
            group: None,
            project,
        })
    }

    fn registered_board(
        &self,
        project_id: &str,
        applied: BoardApplied,
    ) -> Result<RegisteredBoard, ToolError> {
        let (mut lanes, mut boards) = (Ok(Vec::new()), Ok(Vec::new()));
        self.app
            .with_project_database(project_id, &mut |connection| {
                lanes = SwimlaneRepository::new(connection, &SystemStamps).list_home();
                boards = BoardRepository::new(connection, &SystemStamps).list();
            })?;
        let shown = lanes?.into_iter().filter(|lane| !lane.is_ghost);
        let boards = boards?;
        let names = boards.iter().map(|board| board_name_of(board).to_owned());
        Ok(RegisteredBoard {
            source: if applied.is_applied {
                BoardSource::TeamFile
            } else {
                BoardSource::DefaultColumns
            },
            columns: shown.map(|lane| lane.name).collect(),
            warnings: applied.warnings,
            names: (boards.len() > 1).then(|| names.collect()),
        })
    }

    /// Saves the base branch of a new project, and says where it came from.
    async fn settle_base_branch(
        &self,
        folder: &str,
        request: &Request,
        team_branch: Option<String>,
        reports: &ToolReports,
    ) -> Result<RegisteredBaseBranch, ToolError> {
        let requested = request.branch.as_deref();
        let team_branch = team_branch.filter(|branch| !branch.is_empty());
        let mut chosen = self
            .choose_base_branch(folder, requested, team_branch.as_deref())
            .await;
        let mut overrode_team_file = None;
        if let (Some(requested), Some(team_branch)) = (requested, team_branch)
            && requested != team_branch
        {
            match self.write_local_base_branch(folder, requested, reports) {
                Ok(()) => overrode_team_file = Some(team_branch),
                Err(warning) => chosen.warnings.push(warning),
            }
        }
        Ok(RegisteredBaseBranch {
            effective: self.app.default_base_branch(folder)?,
            source: chosen.source,
            overrode_team_file,
            warnings: chosen.warnings,
        })
    }

    async fn choose_base_branch(
        &self,
        folder: &str,
        requested: Option<&str>,
        team_branch: Option<&str>,
    ) -> ChosenBranch {
        let (branch, source) = if let Some(requested) = requested {
            (requested.to_owned(), BaseBranchSource::Argument)
        } else if let Some(team_branch) = team_branch {
            (team_branch.to_owned(), BaseBranchSource::TeamFile)
        } else if let Some(checked_out) = self.checked_out_branch(folder).await {
            (checked_out, BaseBranchSource::CheckedOutBranch)
        } else {
            ("main".to_owned(), BaseBranchSource::Default)
        };
        let mut overrides = self.app.project_overrides(folder).unwrap_or_default();
        let mut git = match overrides.get("git") {
            Some(Value::Object(git)) => git.clone(),
            _ => Values::new(),
        };
        git.insert("defaultBaseBranch".to_owned(), json!(branch));
        overrides.insert("git".to_owned(), Value::Object(git));
        self.app.save_project_overrides(folder, overrides);
        let mut warnings = Vec::new();
        if !self.app.project_overrides_written(folder).await {
            warnings.push(
                "The base branch could not be saved to the project's settings. Set it in Settings > Git."
                    .to_owned(),
            );
        }
        if self.has_branch(folder, &branch).await == Some(false) {
            warnings.push(format!(
                "The repository has no branch named {branch} yet, locally or on a remote. New task worktrees need it."
            ));
        }
        ChosenBranch { source, warnings }
    }

    async fn checked_out_branch(&self, folder: &str) -> Option<String> {
        let arguments = ["symbolic-ref", "--quiet", "--short", "HEAD"];
        let printed = self
            .app
            .git_output(folder, &arguments, GIT_READ_TIMEOUT)
            .await?;
        Some(trim(&printed).to_owned()).filter(|branch| !branch.is_empty())
    }

    /// `None` when git cannot say.
    async fn has_branch(&self, folder: &str, branch: &str) -> Option<bool> {
        let (local, remote) = (
            format!("refs/heads/{branch}"),
            format!("refs/remotes/*/{branch}"),
        );
        let arguments = ["for-each-ref", "--format=%(refname)", &local, &remote];
        let printed = self
            .app
            .git_output(folder, &arguments, GIT_READ_TIMEOUT)
            .await?;
        Some(!trim(&printed).is_empty())
    }

    /// Writes the branch to `kangentic.local.json`, or answers why it did not.
    fn write_local_base_branch(
        &self,
        folder: &str,
        branch: &str,
        reports: &ToolReports,
    ) -> Result<(), String> {
        let file = self.platform.join(&[folder, LOCAL_FILE]);
        let unreadable = || {
            format!(
                "{LOCAL_FILE} could not be read, so the base branch was not written to it. {TEAM_FILE}'s branch applies."
            )
        };
        let text = match self.files.read(&file) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) if is_not_found(&error) => String::new(),
            Err(_) => return Err(unreadable()),
        };
        let mut settings = if trim(&text).is_empty() {
            Values::new()
        } else {
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            match parse_json(text) {
                Ok(Value::Object(settings)) => settings,
                Ok(_) => {
                    return Err(format!(
                        "{LOCAL_FILE} is not a JSON object, so the base branch was not written to it. {TEAM_FILE}'s branch applies."
                    ));
                }
                Err(_) => return Err(unreadable()),
            }
        };
        settings.insert("defaultBaseBranch".to_owned(), json!(branch));
        atomic_write_json(&*self.disk, Path::new(&file), &Value::Object(settings)).map_err(
            |error| {
                let facts = Facts {
                    error: caught_error(&error),
                    ..Facts::default()
                };
                reports.command_step_failed(
                    COMMAND,
                    "local_board_write",
                    &Caught::new(facts, None),
                );
                format!("{LOCAL_FILE} could not be written, so {TEAM_FILE}'s base branch applies.")
            },
        )
    }
}

async fn host_board(
    hosts: &dyn RegistrationHosts,
    host_id: &str,
    folder: &str,
    warnings: &mut Vec<String>,
    reports: &ToolReports,
) -> HostBoard {
    let file = host_team_file_path(folder);
    match hosts
        .read_file(host_id, &file, HOST_TEAM_FILE_MAX_BYTES)
        .await
    {
        Ok(read) => match classify_host_team_read(read) {
            HostTeamSnapshot::Present(content) => HostBoard::Present(content),
            HostTeamSnapshot::Missing => HostBoard::Missing,
            HostTeamSnapshot::TooLarge => {
                warnings.push(format!(
                    "{} The default columns were kept.",
                    HostTeamProblem::TooLarge.reason().english()
                ));
                HostBoard::Failed
            }
            HostTeamSnapshot::Unreachable(_) => HostBoard::Failed,
        },
        Err(error) => {
            reports.command_step_failed(COMMAND, "host_board_read", error.caught());
            warnings.push(format!(
                "{TEAM_FILE} could not be read from the host, so the default columns were kept. {error}"
            ));
            HostBoard::Failed
        }
    }
}
