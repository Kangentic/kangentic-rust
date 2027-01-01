//! `idle-restart-keeps-recap.ts`

use std::rc::Rc;

use kangentic_automations::turn_end::RecapTurns;

use crate::app::Failure;
use crate::projects::project_repos::ProjectRepos;

/// How `restartSessionForSettingsChange` ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsRestart {
    Restarted,
    /// Why it did not restart.
    Declined(String),
}

/// `restartIdleKeepingRecap`: restarts the session of a task whose agent does nothing, so that new settings hold.
/// A recap that the old session still had to answer goes on in the new one.
///
/// `restart` is `restartSessionForSettingsChange`.
///
/// # Errors
/// What `restart` fails with.
pub async fn restart_idle_keeping_recap(
    recaps: &Rc<RecapTurns>,
    repos: &ProjectRepos,
    project_id: &str,
    task_id: &str,
    from_session_id: Option<&str>,
    restart: impl AsyncFnOnce() -> Result<SettingsRestart, Failure>,
) -> Result<SettingsRestart, Failure> {
    let Some(from_session_id) = from_session_id.filter(|session| recaps.kind(session).is_some())
    else {
        return restart().await;
    };
    // A board that cannot be read has no answer, which is no failure of the restart.
    let task_session = || {
        let repos = repos.of(Some(project_id)).ok()?;
        let task = repos.tasks().get_by_id(task_id).ok()?;
        task?.session_id
    };
    let result = recaps
        .carry_across(from_session_id, restart, || Ok(task_session()))
        .await?;
    if result == SettingsRestart::Restarted
        && let Some(replacement) = task_session().filter(|session| !session.is_empty())
    {
        recaps.forget(&replacement, true);
    }
    Ok(result)
}
