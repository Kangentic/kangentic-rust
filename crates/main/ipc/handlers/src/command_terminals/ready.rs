//! A shell that is ready before the next Command Terminal is asked for.
//!
//! 0.74.0 opens the shell of a terminal once the user has asked for it, and then waits for its profile. Here the window
//! says when somebody is about to ask. The shell gets the ids and the environment that the next start will have, and
//! `ReadyShells` gives it to that start only when it would have opened the same one.

use kangentic_agent_common::shared::paths::quote_arg;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_types::{DEFAULT_AGENT, Project, SpawnTransientSessionInput};

use super::start::{StartCommandTerminalInput, Starting, TerminalCommand, session_input};
use super::{CliSearch, CommandTerminals};
use crate::app::Failure;

/// What a start needs to get the shell.
#[derive(Debug, Clone)]
pub(super) struct ReadyStart {
    pub project_id: String,
    pub tag: String,
    pub session_id: String,
    /// The commit the folder was on. What a shell reads as it starts can be another on the next.
    pub commit: String,
}

impl CommandTerminals {
    /// Opens a shell for the next terminal of the project, when there is none yet. Nobody waits for it, and a start
    /// without it goes as it always did.
    pub async fn make_ready(&self, project_id: &str) {
        if self.is_making_ready.replace(true) {
            return;
        }
        if let Err(error) = self.open_ready(project_id).await {
            // The start says it when the user asks for the terminal.
            tracing::info!("[COMMAND_TERMINAL] no shell is ready: {error}");
        }
        self.is_making_ready.set(false);
    }

    async fn open_ready(&self, project_id: &str) -> Result<(), Failure> {
        let sessions = &self.parts.sessions;
        let is_there = self.ready.borrow().as_ref().is_some_and(|ready| {
            ready.project_id == project_id && sessions.is_shell_ready(&ready.session_id)
        });
        if is_there {
            return Ok(());
        }
        let Some(project) = self.parts.repos.projects.get(project_id)? else {
            return Ok(());
        };
        // A shell on a host is the host's.
        if project.remote.as_ref().is_some_and(Option::is_some) {
            return Ok(());
        }
        let starts = self.fresh_starts.get();
        let Some((ready, request)) = self.ready_request(&project).await? else {
            return Ok(());
        };
        if starts != self.fresh_starts.get() {
            // The terminal it was for opens its own shell already.
            return Ok(());
        }
        sessions.open_ready_shell(request).await?;
        if starts != self.fresh_starts.get() {
            // The same, while the start of the shell was prepared.
            sessions.end_ready_shell(&ready.session_id);
            return Ok(());
        }
        *self.ready.borrow_mut() = Some(ready);
        Ok(())
    }

    /// The start of a fresh terminal, as far as its shell sees it. The command names only the agent's program, because
    /// the rest of it changes nothing for the shell.
    async fn ready_request(
        &self,
        project: &Project,
    ) -> Result<Option<(ReadyStart, SpawnRequest)>, Failure> {
        let parts = &self.parts;
        let project_root = resolve_project_root(&project.path);
        let config = parts.settings.effective(project_root);
        let agent_name = match project.default_agent.as_str() {
            "" => DEFAULT_AGENT,
            name => name,
        };
        let Some(agent) = parts.agents.get(agent_name) else {
            return Ok(None);
        };
        // The host is told as the shell opens whether the id of the conversation is known, and here it is not yet.
        if !agent.supports_caller_session_id() && agent.creates_session_id() {
            return Ok(None);
        }
        let git = parts.git.at(project_root).await?;
        // A folder with no commit has nothing to compare, so it gets no shell.
        git.head().await?;
        let Some(commit) = git.commit() else {
            return Ok(None);
        };
        let search = CliSearch {
            project_path: &project.path,
            cwd: project_root,
            agent: &*agent,
            chosen: config
                .agent
                .cli_paths
                .get(agent_name)
                .and_then(Option::as_deref),
            require_remote: false,
        };
        let Some(cli) = parts.clis.find(search).await? else {
            return Ok(None);
        };
        // The shell of a CLI in another place, such as WSL, is not one of this computer.
        if cli.cli_target.is_some() || cli.remote.is_some() {
            return Ok(None);
        }
        let shell = parts.sessions.shell().await?;
        let [tag, session_id] = [(); 2].map(|()| parts.repos.stamps.new_id());
        let input = StartCommandTerminalInput {
            asked: SpawnTransientSessionInput {
                project_id: project.id.clone(),
                board_prompt_id: None,
                slot: None,
                branch: None,
                cols: None,
                rows: None,
                resume_agent_session_id: None,
            },
            unattended: false,
        };
        let starting = Starting {
            project,
            input: &input,
            restore: None,
            project_root,
            config: &config,
            resume: None,
            resume_id: None,
            board_prompt: None,
            agent: &agent,
            cli: &cli,
            shell: &shell,
            tag: &tag,
            session_id: &session_id,
        };
        let platform = parts.disk.platform;
        let session_dir = platform.join(&[project_root, ".kangentic", "sessions", &session_id]);
        let launch = parts.shims.resolve(&cli.cli_path, Some(&shell), None).await;
        let options = self.command_options(&starting, &launch, &session_dir).await;
        let own_env = agent.build_env(&options)?;
        let command = TerminalCommand {
            command: quote_arg(&options.agent_path, Some(&shell), platform),
            env: parts
                .accounts
                .session_env(own_env, options.account.as_ref()),
            options,
            typed_opening: None,
            input_in_alternate_screen: false,
            fresh: None,
        };
        let request = SpawnRequest {
            input: session_input(&starting, command, "", ""),
            agent: Some(agent.parser()),
        };
        let ready = ReadyStart {
            project_id: project.id.clone(),
            tag,
            session_id,
            commit,
        };
        Ok(Some((ready, request)))
    }

    /// What a fresh start of this project takes over, once its folder is on the branch. `commit` is where the folder is,
    /// when git has said it. A start that fails before its terminal opens has to end the shell.
    pub(super) async fn take_ready(
        &self,
        project_id: &str,
        project_root: &str,
        commit: Option<String>,
    ) -> Option<ReadyStart> {
        self.fresh_starts.set(self.fresh_starts.get() + 1);
        let ready = self
            .ready
            .borrow_mut()
            .take_if(|ready| ready.project_id == project_id)?;
        let sessions = &self.parts.sessions;
        // From here on a hint for the next terminal leaves the shell alone.
        if !sessions.claim_ready_shell(&ready.session_id) {
            return None;
        }
        let commit = match commit {
            Some(commit) => Some(commit),
            None => self.commit_of(project_root).await,
        };
        if commit.as_ref() != Some(&ready.commit) {
            sessions.end_ready_shell(&ready.session_id);
            return None;
        }
        Some(ready)
    }

    async fn commit_of(&self, project_root: &str) -> Option<String> {
        let git = self.parts.git.at(project_root).await.ok()?;
        git.head().await.ok()?;
        git.commit()
    }
}
