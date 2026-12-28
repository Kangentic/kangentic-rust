//! The projects a preview opens: clones of the worktree it runs from, so that nothing done in a preview
//! changes that worktree.
//!
//! A clone is made without its files, which is quick, and opened. [`PreviewClones::fill`] puts the files in
//! once the board is up.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, Files, is_not_found};
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over, variable};
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use kangentic_config::databases::OpenError;
use kangentic_db_repositories::RepositoryError;
use kangentic_run_guard::RunRefused;
use kangentic_shared_domain::js;
use kangentic_shared_types::{DEFAULT_AGENT, Project, ProjectCreateInput};
use serde_json::{Map, Value, json};
use tokio::time::sleep;

use crate::app_data::AppData;
use crate::loose::parse_json;
use crate::{blocking, iso_string};

/// The cheapest model and effort: a preview shows the app, and an agent in it need not do good work.
const PREVIEW_MODEL: &str = "haiku";
const PREVIEW_EFFORT: &str = "low";
/// What a column on `auto` gets, which the cheap model does not offer.
const PREVIEW_PERMISSION_MODE: &str = "acceptEdits";
const AUTO_MODE: &str = "auto";
const PLAN_MODE: &str = "plan";

const CLONE_ATTEMPTS: u32 = 3;
/// Another session's git can pack an object away in the middle of a clone. Two waits outlast that.
const CLONE_RETRY_DELAY: Duration = Duration::from_secs(4);
const REMOVE_RETRIES: u32 = 5;
const REMOVE_RETRY_DELAY: Duration = Duration::from_millis(200);

/// In the `.git` of a clone that has its files. A second fill would throw away what an agent did since.
const FILLED_MARKER: &str = "kangentic-preview-filled";
const TEAM_CONFIG: &str = "kangentic.json";
const LOCAL_CONFIG: &str = "kangentic.local.json";
const CEILING: &str = "GIT_CEILING_DIRECTORIES";

/// Why there is no clone.
#[derive(Debug, thiserror::Error)]
pub enum PreviewCloneError {
    #[error(transparent)]
    Refused(#[from] RunRefused),
    #[error("Refusing to clear {folder}: it is not a preview clone folder under {root}")]
    NotAClone { folder: String, root: String },
    #[error(transparent)]
    Git(#[from] ExecError),
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Projects(#[from] RepositoryError),
    #[error(transparent)]
    Database(#[from] OpenError),
}

/// The agents, which ask a person whether to trust a folder they do not know. Nobody answers in a preview.
#[async_trait]
pub trait PreviewAgents: Send + Sync {
    /// `ensureTrust(folder)` of the agent's adapter. Fine for an agent there is none for.
    ///
    /// # Errors
    /// With what the agent's settings refused.
    async fn ensure_trust(&self, agent: &str, folder: &str) -> Result<(), String>;

    /// `declineExternalInstructionImports(folder)`: the clone is below a checkout whose instructions it would
    /// ask to load. Fine for an agent that does not ask.
    ///
    /// # Errors
    /// With what the agent's settings refused.
    async fn decline_external_instruction_imports(
        &self,
        agent: &str,
        folder: &str,
    ) -> Result<(), String>;
}

/// Runs git in the clones of a preview.
#[derive(Clone)]
pub struct PreviewGit {
    pub off_main: Arc<OffMain>,
    /// This process's own.
    pub environment: Environment,
    pub platform: Platform,
}

impl PreviewGit {
    /// `runPreviewGit(repoPath, args, env)`: in the repository of that folder, and never in one above it.
    ///
    /// A clone sits below the worktree the preview runs from. When a clone has no `.git`, git looks in the
    /// folders above and finds that worktree, and a `reset --hard` meant for the clone wipes it.
    ///
    /// # Errors
    /// When git fails, or there is no repository in the folder.
    pub async fn run(
        &self,
        repository: &str,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Result<ExecOutput, ExecError> {
        let above = self.platform.dirname(&self.platform.resolve(&[repository]));
        let inherited = variable(&self.environment, CEILING, self.platform);
        let ceilings = inherited.into_iter().filter(|ceiling| !ceiling.is_empty());
        let ceilings: Vec<&str> = ceilings.chain([above.as_str()]).collect();
        let ceilings = ceilings.join(if self.platform.is_windows() { ";" } else { ":" });
        let own = env.iter().map(|(name, value)| (*name, Some(*value)));
        let env =
            child_process_env_over(&self.environment, own.chain([(CEILING, Some(&*ceilings))]));
        let args: Vec<String> = args.iter().map(|argument| (*argument).to_owned()).collect();
        // The original names the folder with `-C`, which the guard around the port's git refuses.
        let options = ExecOptions {
            cwd: Some(repository.to_owned()),
            env: Some(env),
            ..ExecOptions::default()
        };
        self.off_main.exec_file_async("git", &args, options).await
    }
}

/// What the clones are built from.
#[derive(Clone)]
pub struct PreviewCloneParts {
    pub app: AppData,
    pub git: PreviewGit,
    pub agents: Arc<dyn PreviewAgents>,
    pub files: Arc<dyn Files>,
    pub clock: Arc<dyn Clock>,
}

/// The clones of this launch.
#[derive(Clone)]
pub struct PreviewClones {
    parts: PreviewCloneParts,
    created: Arc<AtomicU32>,
    has_no_plan_mode: bool,
}

impl PreviewClones {
    #[must_use]
    pub fn new(parts: PreviewCloneParts) -> Self {
        Self {
            parts,
            created: Arc::default(),
            has_no_plan_mode: false,
        }
    }

    /// Also takes the plan mode out of their columns, in which a real agent answers with a larger model than it was started on.
    /// The original leaves it in.
    #[must_use]
    pub fn without_plan_mode(self) -> Self {
        Self {
            has_no_plan_mode: true,
            ..self
        }
    }

    pub(crate) fn parts(&self) -> &PreviewCloneParts {
        &self.parts
    }

    /// `previewProjectsRoot()`. The original keeps them in the data folder itself. The port opens projects
    /// only in the folder its guard names, so here they are in that one.
    ///
    /// # Errors
    /// When the guard refuses the folder.
    pub fn root(&self) -> Result<String, RunRefused> {
        let paths = self.parts.app.databases.paths();
        let root = paths.guard().test_projects_dir().join("preview-projects");
        Ok(paths.check_project(&root)?.to_string_lossy().into_owned())
    }

    /// The handler of `DEV_CREATE_EPHEMERAL_PROJECT`: a new clone, which gets its files in the background.
    ///
    /// # Errors
    /// See [`Self::create`].
    pub async fn create_and_fill(&self, worktree: &str) -> Result<Project, PreviewCloneError> {
        let project = self.create(worktree).await?;
        let (clones, path) = (self.clone(), project.path.clone());
        tokio::spawn(async move { clones.fill(&path).await });
        Ok(project)
    }

    /// `createPreviewClone(context, worktreePath)`: clones the worktree and registers the clone as the next
    /// "Project N". It does not open it. A clone that is there already is taken as it is, with its project.
    ///
    /// # Errors
    /// When the guard refuses the folder, git cannot clone, or a database fails.
    pub async fn create(&self, worktree: &str) -> Result<Project, PreviewCloneError> {
        let index = self.created.fetch_add(1, Ordering::Relaxed) + 1;
        let root = self.root()?;
        let folder = (self.parts.git.platform).join(&[&root, &format!("project-{index}")]);
        let paths = self.parts.app.databases.paths();
        let folder = paths
            .check_project(folder.as_ref())?
            .to_string_lossy()
            .into_owned();
        self.ensure_clone(&folder, &root, worktree).await?;
        // Both before the board opens, or it starts with columns of its own and changes them later.
        self.checkout_team_config(&folder).await;
        self.force_cheap_models(&folder).await;

        let (clones, clone_folder) = (self.clone(), folder.clone());
        let project =
            blocking(move || clones.register(&format!("Project {index}"), &clone_folder)).await?;
        if let Err(error) = self.trust(&project.default_agent, &folder).await {
            tracing::warn!("[DEV] Preview trust seeding failed for {folder}: {error}");
        }
        let (app, id) = (self.parts.app.clone(), project.id.clone());
        blocking(move || {
            app.with_projects(|projects| {
                // A new project comes first. Last keeps the order they were made in.
                let mut ids: Vec<String> = projects
                    .list()?
                    .into_iter()
                    .map(|project| project.id)
                    .collect();
                ids.retain(|other| *other != id);
                ids.push(id);
                projects.reorder(&ids)
            })
        })
        .await?;
        Ok(project)
    }

    fn register(&self, name: &str, folder: &str) -> Result<Project, PreviewCloneError> {
        let (app, platform) = (&self.parts.app, self.parts.git.platform);
        let project = app.with_projects(|projects| {
            let mut matching = projects.list()?;
            matching.retain(|project| is_same_path(&project.path, folder, platform));
            let mut matching = matching.into_iter();
            let adopted = matching.next();
            let mut removed = 0;
            for duplicate in matching {
                projects.delete(&duplicate.id)?;
                removed += 1;
            }
            if removed > 0 {
                tracing::warn!(
                    "[DEV] Removed {removed} duplicate \"{name}\" project row(s) left by an earlier preview."
                );
            }
            match adopted {
                Some(project) => Ok(project),
                None => projects.create(&ProjectCreateInput {
                    name: name.to_owned(),
                    path: folder.to_owned(),
                    remote: None,
                    github_url: None,
                    default_agent: Some(DEFAULT_AGENT.to_owned()),
                    default_model: Some(Some(PREVIEW_MODEL.to_owned())),
                    default_effort: Some(Some(PREVIEW_EFFORT.to_owned())),
                }),
            }
        })?;
        // Opening it makes its tables and its first columns.
        app.databases.project(&project.id)?;
        Ok(project)
    }

    async fn trust(&self, agent: &str, folder: &str) -> Result<(), String> {
        let agents = &self.parts.agents;
        agents.ensure_trust(agent, folder).await?;
        agents
            .decline_external_instruction_imports(agent, folder)
            .await
    }

    /// `ensurePreviewClone(cloneDir, worktreePath)`. A folder with no `.git` is what a cleanup left.
    async fn ensure_clone(
        &self,
        folder: &str,
        root: &str,
        worktree: &str,
    ) -> Result<(), PreviewCloneError> {
        let git_folder = self.parts.git.platform.join(&[folder, ".git"]);
        if self.exists(git_folder).await {
            return Ok(());
        }
        let (files, platform) = (&self.parts.files, self.parts.git.platform);
        clear(files, platform, folder, root).await?;
        let args = ["clone", "--no-checkout", "--local", worktree, folder].map(str::to_owned);
        let mut attempt = 1;
        loop {
            let off_main = &self.parts.git.off_main;
            // Both folders are named in full. The guard around the port's git asks for one to start in.
            let options = ExecOptions {
                cwd: Some(worktree.to_owned()),
                ..ExecOptions::default()
            };
            let cloned = off_main.exec_file_async("git", &args, options);
            let Err(error) = cloned.await else {
                return Ok(());
            };
            if attempt >= CLONE_ATTEMPTS {
                return Err(error.into());
            }
            tracing::warn!(
                "[DEV] Preview clone attempt {attempt} of {CLONE_ATTEMPTS} failed, retrying: {error}"
            );
            sleep(CLONE_RETRY_DELAY).await;
            if let Err(clear_error) = clear(files, platform, folder, root).await {
                // Git would refuse the folder, so this is the error that says something.
                tracing::warn!("[DEV] Could not clear the failed preview clone: {clear_error}");
                return Err(error.into());
            }
            attempt += 1;
        }
    }

    async fn exists(&self, path: String) -> bool {
        let files = Arc::clone(&self.parts.files);
        blocking(move || files.exists(&path)).await
    }

    /// `checkoutTeamConfig(cloneDir)`: the board of the worktree's last commit.
    async fn checkout_team_config(&self, folder: &str) {
        let args = ["checkout", "HEAD", "--", TEAM_CONFIG];
        if let Err(error) = self.parts.git.run(folder, &args, &[]).await {
            tracing::warn!("[DEV] Preview team-config checkout failed for {folder}: {error}");
        }
    }

    /// `forcePreviewCheapModels(cloneDir)`: writes `kangentic.local.json`, which goes over the team's board.
    async fn force_cheap_models(&self, folder: &str) {
        let (parts, clone_folder) = (self.parts.clone(), folder.to_owned());
        let replaced: &[&str] = if self.has_no_plan_mode {
            &[AUTO_MODE, PLAN_MODE]
        } else {
            &[AUTO_MODE]
        };
        let forced = blocking(move || {
            let path = |name| parts.git.platform.join(&[&clone_folder, name]);
            if !parts.files.exists(&path(TEAM_CONFIG)) {
                return Ok(());
            }
            let team = parts.files.read_text(&path(TEAM_CONFIG))?;
            match cheap_overrides(&team, replaced)? {
                Some(local) => parts.files.write(&path(LOCAL_CONFIG), local.as_bytes()),
                None => Ok(()),
            }
        });
        if let Err(error) = forced.await {
            tracing::warn!("[DEV] Preview cheap-model override failed for {folder}: {error}");
        }
    }

    /// `fillPreviewClone(clonePath)`: puts the files in, once for each clone.
    pub async fn fill(&self, folder: &str) {
        let marker = self
            .parts
            .git
            .platform
            .join(&[folder, ".git", FILLED_MARKER]);
        if self.exists(marker.clone()).await {
            return;
        }
        if let Err(error) = self
            .parts
            .git
            .run(folder, &["reset", "--hard", "HEAD"], &[])
            .await
        {
            tracing::warn!("[DEV] Background working-tree fill failed for {folder}: {error}");
            return;
        }
        let (files, now) = (
            Arc::clone(&self.parts.files),
            iso_string(self.parts.clock.now_ms()),
        );
        if let Err(error) = blocking(move || files.write(&marker, now.as_bytes())).await {
            tracing::warn!(
                "[DEV] Working tree filled, but the fill marker could not be written for {folder}: {error}"
            );
        }
    }
}

/// `clearPreviewCloneFolder(cloneDir)`. It removes only what is directly in the folder of the clones.
async fn clear(
    files: &Arc<dyn Files>,
    platform: Platform,
    folder: &str,
    root: &str,
) -> Result<(), PreviewCloneError> {
    let (looking, path) = (Arc::clone(files), folder.to_owned());
    if !blocking(move || looking.exists(&path)).await {
        return Ok(());
    }
    if platform.dirname(&platform.resolve(&[folder])) != platform.resolve(&[root]) {
        return Err(PreviewCloneError::NotAClone {
            folder: folder.to_owned(),
            root: root.to_owned(),
        });
    }
    let mut retries = 0;
    loop {
        let (files, folder) = (Arc::clone(files), folder.to_owned());
        let removed = blocking(move || match files.link_stat(&folder)?.kind {
            EntryKind::Directory => files.remove_tree(&folder),
            _ => files.remove_file(&folder),
        });
        match removed.await {
            Ok(()) => return Ok(()),
            Err(error) if is_not_found(&error) => return Ok(()),
            Err(error) if retries == REMOVE_RETRIES => return Err(error.into()),
            Err(_) => retries += 1,
        }
        sleep(REMOVE_RETRY_DELAY * retries).await;
    }
}

/// The text of `kangentic.local.json` for this board: every column on the cheap model, and on some a few
/// automations to look at. `None` when the board has no column with an id, because a column the team's file
/// does not know would be added as a new one.
fn cheap_overrides(team: &str, replaced_modes: &[&str]) -> io::Result<Option<String>> {
    let team: Value = parse_json(team).map_err(io::Error::other)?;
    let Some(columns) = team.get("columns").and_then(Value::as_array) else {
        return Ok(None);
    };
    if columns.iter().any(Value::is_null) {
        return Err(io::Error::other("a column is null"));
    }
    let overrides: Vec<Value> = columns
        .iter()
        .filter_map(|column| override_of(column, replaced_modes))
        .collect();
    if overrides.is_empty() {
        return Ok(None);
    }
    let local = js::stringify_pretty(&json!({ "version": 1, "columns": overrides }));
    Ok(Some(format!("{local}\n")))
}

fn override_of(column: &Value, replaced_modes: &[&str]) -> Option<Value> {
    let text = |key: &str| column.get(key).and_then(Value::as_str);
    let mut fields = Map::new();
    fields.insert("id".to_owned(), json!(text("id")?));
    fields.insert("modelOverride".to_owned(), json!(PREVIEW_MODEL));
    fields.insert("effortOverride".to_owned(), json!(PREVIEW_EFFORT));
    // The original replaces only `auto`: `plan` is a way of working, not how much an agent may do.
    if text("permissionMode").is_some_and(|mode| replaced_modes.contains(&mode)) {
        fields.insert("permissionMode".to_owned(), json!(PREVIEW_PERMISSION_MODE));
    }
    if let Some(automations) = text("name").and_then(shown_automations) {
        fields.insert("automations".to_owned(), automations);
    }
    Some(Value::Object(fields))
}

/// `PREVIEW_AUTOMATIONS_BY_COLUMN`: automations that show each way a list can look. All are off, so a move in a
/// preview runs and sends nothing. The columns that have automations in the team's own file are left out,
/// because these would replace them.
fn shown_automations(column: &str) -> Option<Value> {
    match column {
        "Executing" => Some(json!({
            "onEnter": [
                { "name": "Tell the agent", "type": "send_message", "enabled": false, "message": "Pick up {{title}} and start on {{branchName}}.", "mode": "immediate" },
                { "name": "Install dependencies", "type": "run_script", "enabled": false, "script": "npm ci", "timeoutMinutes": 5 },
                { "name": "Notify me", "type": "notify", "enabled": false, "title": "{{title}}", "body": "moved to {{toColumn}}" },
            ],
            "onTurnEnd": [
                { "name": "Back to planning", "type": "move_to_column", "enabled": false, "condition": { "agent": "The plan needs revising" }, "maxRuns": 2, "targetColumn": "Planning", "message": "{{agentReply}}" },
                { "name": "On to review", "type": "move_to_column", "enabled": false, "condition": { "text": "Ready for review" }, "maxRuns": 1 },
            ],
            "onExit": [
                { "name": "Ping the channel", "type": "webhook", "enabled": false, "url": "https://hooks.example.com/kangentic", "method": "POST" },
            ],
        })),
        "Planning" => Some(json!({
            "onEnter": [
                { "name": "Announce the plan", "type": "notify", "enabled": false, "title": "Planning {{taskNumber}}", "body": "{{title}}" },
            ],
            "onExit": [
                { "name": "Record the decision", "type": "webhook", "enabled": false, "url": "https://hooks.example.com/plans", "method": "POST", "body": "{\"task\":\"{{taskNumber}}\",\"to\":\"{{toColumn}}\"}" },
            ],
        })),
        "To Do" => Some(json!({
            "onExit": [
                { "name": "Wake the agent", "type": "send_message", "enabled": false, "message": "Starting {{title}}.", "mode": "immediate" },
            ],
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
