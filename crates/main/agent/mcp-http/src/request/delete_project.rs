//! What stands between an agent and deleting a project. The user's own delete, in the left panel, asks its own question
//! and has none of these.
//!
//! A delete ends every agent in the project and removes its `.kangentic` with all worktrees, and nothing brings those
//! back. So each check here refuses, and one that cannot be answered refuses too.
//!
//! The original is `mcp-http/delete-project.ts` of the desktop app after 0.74.0.

use std::fmt;

use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_agent_common::platform::Platform;
use kangentic_agent_launch::running_work::{ApprovalDeed, DeedVerb, NamedInQuestion};
use kangentic_git_worktrees::removal::project_checkouts::{CheckoutLoss, ProjectCheckout};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_shared_types::{Project, ValueLocation};

use crate::error::ToolError;
use crate::request::owner_deed::{Acted, IN_THE_LEFT_PANEL};

/// The project an agent wants to delete, and where that agent is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectToDelete {
    pub project_id: String,
    /// The project of the caller's address.
    pub caller_project_id: String,
    /// Its session may run in another project than that.
    pub caller_session_id: Option<String>,
}

/// A project that is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedProject {
    pub name: String,
    /// A folder of it that another program holds.
    pub folder_left: Option<String>,
}

/// What the tool asks for. Each answer comes from the thread that has the sessions.
pub trait ProjectDeletes: Send + Sync {
    /// The question to ask the user, as of now.
    ///
    /// # Errors
    /// When an agent may not delete this project now. Its text says why.
    fn describe(
        &self,
        asked: &ProjectToDelete,
    ) -> BoxFuture<'static, Result<ApprovalDeed, ToolError>>;

    /// Deletes the project when it is still what the user said yes to (`agreed_key`). It goes on when the caller is gone.
    ///
    /// # Errors
    /// As [`describe`](Self::describe), and when the delete fails partway.
    fn delete(
        &self,
        asked: &ProjectToDelete,
        agreed_key: &str,
    ) -> BoxFuture<'static, Result<Acted<DeletedProject>, ToolError>>;
}

/// The ids of what goes with a project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectContents {
    pub board_ids: Vec<String>,
    /// Those in Done too.
    pub task_ids: Vec<String>,
    pub backlog_ids: Vec<String>,
}

/// What is true of a project now. It is asked on the thread where the sessions start, so nothing starts between two
/// questions that have no wait between them.
pub trait ProjectDeleteFacts {
    /// # Errors
    /// When the projects cannot be read.
    fn project(&self, project_id: &str) -> Result<Option<Project>, ToolError>;

    /// The project a session runs in. `None` for one that is not there.
    fn project_of_session(&self, session_id: &str) -> Option<String>;

    /// # Errors
    /// When nobody can tell.
    fn is_folder_of_another_install<'a>(
        &'a self,
        project: &'a Project,
    ) -> LocalBoxFuture<'a, Result<bool, ToolError>>;

    /// The worktrees the project's tasks name, those in Done too.
    ///
    /// # Errors
    /// When the tasks cannot be read.
    fn worktrees_of_tasks(&self, project_id: &str) -> Result<Vec<String>, ToolError>;

    /// Every checkout that would go, with what is only there. Asked for a project on this computer alone.
    ///
    /// # Errors
    /// When a folder cannot be listed.
    fn checkouts<'a>(
        &'a self,
        project: &'a Project,
        of_tasks: Vec<String>,
    ) -> LocalBoxFuture<'a, Result<Vec<ProjectCheckout>, ToolError>>;

    /// Whether the user has it open.
    fn is_open(&self, project_id: &str) -> bool;

    /// Whether an agent or a terminal runs in it or starts.
    fn is_busy(&self, project_id: &str) -> bool;

    /// The titles of the unfinished workflows that it is part of, of other projects too.
    ///
    /// # Errors
    /// When a project cannot be read.
    fn unfinished_workflows(&self, project_id: &str) -> Result<Vec<String>, ToolError>;

    /// # Errors
    /// When the project's database cannot be read.
    fn contents(&self, project_id: &str) -> Result<ProjectContents, ToolError>;

    /// Deletes it, and has every window read the list of projects again. The answer is a folder that stayed. The project
    /// counts as being deleted from the first time this is polled.
    ///
    /// # Errors
    /// When it stops partway.
    fn delete<'a>(
        &'a self,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, ToolError>>;
}

#[track_caller]
fn refused(reason: &str) -> ToolError {
    ToolError::refused(format!("Nothing was deleted. {reason}"))
}

/// `1 task`, `2 tasks`
fn counted(count: usize, noun: &str) -> String {
    let ending = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{ending}")
}

/// A project an agent may delete once the user says yes.
struct Deletable {
    name: String,
    deed: ApprovalDeed,
}

/// The slow reads come first. What can change in a moment, such as a started agent, is read after the last wait, so a
/// delete that begins right after this acts on what is true then.
async fn look_at(
    facts: &dyn ProjectDeleteFacts,
    asked: &ProjectToDelete,
) -> Result<Deletable, ToolError> {
    let id = &*asked.project_id;
    let gone = || refused("That project is no longer there.");
    let before = facts.project(id)?.ok_or_else(gone)?;
    let session = asked.caller_session_id.as_deref();
    let of_session = session.and_then(|session| facts.project_of_session(session));
    if asked.caller_project_id == id || of_session.as_deref() == Some(id) {
        return Err(refused(&format!(
            "You work in \"{}\", and an agent cannot delete the project it works in. {IN_THE_LEFT_PANEL}",
            before.name
        )));
    }
    if facts.is_folder_of_another_install(&before).await? {
        return Err(refused(&format!(
            "The folder of \"{}\" belongs to another Kangentic install, and deleting the project would remove that one's files.",
            before.name
        )));
    }
    let worktrees = worktrees_with_nothing_to_lose(facts, &before).await?;

    // No wait below this line.
    let project = facts.project(id)?.ok_or_else(gone)?;
    let name = &project.name;
    if facts.is_open(id) {
        return Err(refused(&format!(
            "\"{name}\" is the project open in Kangentic. Ask the user to open another one first, or to delete it in the left panel."
        )));
    }
    if facts.is_busy(id) {
        return Err(refused(&format!(
            "An agent or a terminal is running in \"{name}\". It has to be stopped first."
        )));
    }
    let workflows = facts.unfinished_workflows(id)?;
    if !workflows.is_empty() {
        let titles: Vec<_> = workflows
            .iter()
            .map(|title| format!("\"{title}\""))
            .collect();
        return Err(refused(&format!(
            "\"{name}\" is used by {}: {}. Each has to finish or be deleted first.",
            counted(workflows.len(), "unfinished workflow"),
            titles.join(", ")
        )));
    }
    Ok(Deletable {
        deed: deed_of(&project, facts.contents(id)?, worktrees),
        name: project.name,
    })
}

fn deed_of(project: &Project, contents: ProjectContents, worktrees: Vec<String>) -> ApprovalDeed {
    let ProjectContents {
        board_ids,
        task_ids,
        backlog_ids,
    } = contents;
    let remote = project.remote.as_ref().and_then(Option::as_ref);
    let paths = AgentPaths::for_project(&project.path, remote, Platform::current());
    let (name, folder) = (&project.name, &paths.project_folder);
    let mut counts = vec![
        counted(board_ids.len(), "board"),
        counted(task_ids.len(), "task"),
    ];
    if !backlog_ids.is_empty() {
        counts.push(counted(backlog_ids.len(), "backlog item"));
    }
    let worktree_count = counted(worktrees.len(), "worktree");
    let what = if paths.location() == ValueLocation::Host {
        // A delete touches nothing on a host.
        format!(
            "with its {}. On the host, the repository, its branches and {worktree_count} stay.",
            counts.join(", ")
        )
    } else {
        counts.push(worktree_count);
        format!(
            "with its {}. The repository and its branches stay.",
            counts.join(", ")
        )
    };
    let subject = format!("project:{}", project.id);
    let mut key = vec![subject.clone(), name.clone(), folder.clone()];
    for mut ids in [board_ids, task_ids, backlog_ids, worktrees] {
        ids.sort_unstable();
        key.append(&mut ids);
    }
    ApprovalDeed {
        verb: DeedVerb::Delete,
        subject,
        key: key.join("\n"),
        done_to: NamedInQuestion::Project { name: name.clone() },
        also_named: vec![NamedInQuestion::Folder {
            path: folder.clone(),
        }],
        question: format!(
            "This deletes the project \"{name}\" at {folder}, {what}\nDo you want to delete it?"
        ),
    }
}

/// The project's worktrees, once none holds work that is nowhere else.
async fn worktrees_with_nothing_to_lose(
    facts: &dyn ProjectDeleteFacts,
    project: &Project,
) -> Result<Vec<String>, ToolError> {
    let of_tasks = facts.worktrees_of_tasks(&project.id)?;
    // On this computer it has only stand-ins for the worktrees on its host, and those stay.
    if project.remote.as_ref().and_then(Option::as_ref).is_some() {
        return Ok(of_tasks);
    }
    let checkouts = facts.checkouts(project, of_tasks).await?;
    let platform = Platform::current();
    let reasons = [
        (CheckoutLoss::UncommittedFiles, "have uncommitted files"),
        (
            CheckoutLoss::CommitsOnNoBranch,
            "have commits that are on no branch",
        ),
        (CheckoutLoss::OwnRepository, "are repositories of their own"),
        (CheckoutLoss::Unreadable, "could not be read"),
    ];
    let reasons: Vec<_> = reasons
        .into_iter()
        .filter_map(|(loss, text)| {
            let names: Vec<_> = checkouts
                .iter()
                .filter(|checkout| checkout.loss == loss)
                .map(|checkout| platform.basename(&checkout.folder))
                .collect();
            (!names.is_empty()).then(|| format!("These {text}: {}.", names.join(", ")))
        })
        .collect();
    if !reasons.is_empty() {
        return Err(refused(&format!(
            "Worktrees of \"{}\" may hold work that is nowhere else. {} {IN_THE_LEFT_PANEL}",
            project.name,
            reasons.join(" ")
        )));
    }
    Ok(checkouts
        .into_iter()
        .map(|checkout| checkout.folder)
        .collect())
}

/// The question to ask before a project goes.
///
/// # Errors
/// When an agent may not delete it now. Its text says why.
pub async fn describe_project_delete(
    facts: &dyn ProjectDeleteFacts,
    asked: &ProjectToDelete,
) -> Result<ApprovalDeed, ToolError> {
    Ok(look_at(facts, asked).await?.deed)
}

/// Checks everything again and deletes the project, when what would go is what the user said yes to.
///
/// # Errors
/// As [`describe_project_delete`], and when the delete fails partway.
pub async fn delete_as_agreed(
    facts: &dyn ProjectDeleteFacts,
    asked: &ProjectToDelete,
    agreed_key: &str,
) -> Result<Acted<DeletedProject>, ToolError> {
    let Deletable { name, deed } = look_at(facts, asked).await?;
    if deed.key != agreed_key {
        return Ok(Acted::Changed(deed));
    }
    // Nothing waits between the checks and this, or an agent could start in between.
    let folder_left = facts.delete(&asked.project_id).await?;
    Ok(Acted::Done(DeletedProject { name, folder_left }))
}

impl fmt::Debug for dyn ProjectDeletes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ProjectDeletes")
    }
}

#[cfg(test)]
mod tests;
