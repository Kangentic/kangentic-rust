//! A conversation whose worktree got another name since it last ran.
//!
//! Before folders were named by a task's number, a renamed branch gave the task a folder with a new name. 0.74.0 names
//! none anew, but it moves the conversation only when the task is resumed. So its data can still hold one that waits.

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_analytics::analytics::caught::Caught;

use crate::agent::Agent;
use crate::given;

/// A resume that is about to start, in the task's folder of now.
#[derive(Clone, Copy)]
pub struct ResumeFolders<'a> {
    pub agent: &'a dyn Agent,
    pub platform: Platform,
    pub agent_session_id: Option<&'a str>,
    /// Where the conversation last ran.
    pub old_cwd: Option<&'a str>,
    pub new_cwd: &'a str,
    pub project_path: Option<&'a str>,
    /// Where the agent's CLI runs, when that is not this computer.
    pub place: Option<&'a CliPlace>,
}

/// `migrateResumeCwdIfRenamed`: moves the conversation to where a resume in the new folder looks for it. When that
/// fails the resume goes on as it is.
pub async fn migrate_resume_cwd_if_renamed(resume: ResumeFolders<'_>) {
    let (Some(agent_session_id), Some(old_cwd), Some(project_path)) = (
        given(resume.agent_session_id),
        given(resume.old_cwd),
        given(resume.project_path),
    ) else {
        return;
    };
    let platform = resume.platform;
    if is_same_path(old_cwd, resume.new_cwd, platform)
        || !is_own_worktree(old_cwd, project_path, platform)
    {
        return;
    }
    if let Err(error) = migrate(resume, agent_session_id, old_cwd).await {
        tracing::warn!(
            "[RESUME_MIGRATE] Failed to migrate session history {old_cwd} -> {}: {error}",
            resume.new_cwd
        );
    }
}

/// Whether a folder is a direct child of the project's worktrees. Moving the conversations of any other folder, such
/// as the project's own, would take those of other tasks along.
fn is_own_worktree(folder: &str, project_path: &str, platform: Platform) -> bool {
    let worktrees = platform.join(&[
        &platform.resolve(&[project_path]),
        ".kangentic",
        "worktrees",
    ]);
    let relative = platform.relative(&worktrees, &platform.resolve(&[folder]));
    !relative.is_empty()
        && !relative.starts_with("..")
        && !platform.is_absolute(&relative)
        && !relative.contains(platform.separator())
}

async fn migrate(
    resume: ResumeFolders<'_>,
    agent_session_id: &str,
    old_cwd: &str,
) -> Result<(), Caught> {
    let ResumeFolders {
        agent,
        new_cwd,
        place,
        ..
    } = resume;
    let locating = agent
        .locate_resume_history_file(agent_session_id, new_cwd, place)
        .unwrap_or_else(|| {
            agent.locate_session_history_file(agent_session_id, new_cwd, place, None)
        });
    if given(locating.await?.as_deref()).is_some() {
        return Ok(());
    }
    if let Some(place) = place {
        let place = match place {
            CliPlace::Ssh(host) => format!("host {}", host.host_id),
            CliPlace::Wsl(wsl) => format!("WSL distro {}", wsl.distro),
        };
        tracing::warn!(
            "[RESUME_MIGRATE] Session history {old_cwd} -> {new_cwd} is in {place}; not migrated"
        );
        return Ok(());
    }
    match agent.on_project_relocated(old_cwd, new_cwd) {
        Some(moving) => moving.await,
        None => Ok(()),
    }
}
