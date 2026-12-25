//! The list of projects and its groups: `ipc/handlers/projects.ts`, without making, moving and deleting one.

use std::path::Path;

use kangentic_artifact_viewer::bridge::messages::{git, project_groups, projects};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    GitBranchChoice, GitResolveRefFailure, GitResolveRefResult, Is, Project, ProjectGroup,
};

use super::desk::{Desk, DeskError, Result};

/// In UTF-16 units. No branch, tag or SHA is longer.
const MAX_TYPED_REF_LENGTH: usize = 1024;

pub fn list(desk: &Desk, _: projects::List) -> Result<Vec<Project>> {
    let listed = desk.projects(|projects| projects.list());
    Ok(desk.softly("project:list", Vec::new(), listed, true))
}

pub fn current(desk: &Desk, _: projects::GetCurrent) -> Result<Option<Project>> {
    Ok(desk.softly("project:getCurrent", None, desk.current(), false))
}

pub fn open(desk: &Desk, asked: projects::Open) -> Result<()> {
    desk.open(&asked.id)
}

pub fn rename(desk: &Desk, asked: projects::Rename) -> Result<Project> {
    desk.projects(|projects| projects.rename(&asked.id, &asked.name))
}

pub fn set_default_model(desk: &Desk, asked: projects::SetDefaultModel) -> Result<Project> {
    desk.projects(|projects| projects.set_default_model(&asked.id, asked.model.as_deref()))
}

pub fn set_default_effort(desk: &Desk, asked: projects::SetDefaultEffort) -> Result<Project> {
    desk.projects(|projects| projects.set_default_effort(&asked.id, asked.effort.as_deref()))
}

pub fn reorder(desk: &Desk, asked: projects::Reorder) -> Result<()> {
    desk.projects(|projects| projects.reorder(&asked.ids))
}

pub fn set_group(desk: &Desk, asked: projects::SetGroup) -> Result<()> {
    desk.projects(|projects| projects.set_group(&asked.project_id, asked.group_id.as_deref()))
}

pub fn list_groups(desk: &Desk, _: project_groups::List) -> Result<Vec<ProjectGroup>> {
    let listed = desk.project_groups(|groups| groups.list());
    Ok(desk.softly("projectGroup:list", Vec::new(), listed, true))
}

pub fn create_group(desk: &Desk, asked: project_groups::Create) -> Result<ProjectGroup> {
    desk.project_groups(|groups| groups.create(&asked.input))
}

pub fn update_group(desk: &Desk, asked: project_groups::Update) -> Result<ProjectGroup> {
    desk.project_groups(|groups| groups.update(&asked.id, &asked.name))
}

pub fn delete_group(desk: &Desk, asked: project_groups::Delete) -> Result<()> {
    desk.project_groups(|groups| groups.delete(&asked.id))
}

pub fn reorder_groups(desk: &Desk, asked: project_groups::Reorder) -> Result<()> {
    desk.project_groups(|groups| groups.reorder(&asked.ids))
}

pub fn set_group_collapsed(desk: &Desk, asked: project_groups::SetCollapsed) -> Result<()> {
    desk.project_groups(|groups| groups.set_collapsed(&asked.id, asked.collapsed))
}

/// Whether git has to be asked. Running it is for the task that connects `git-core`. An empty id is the open
/// project (`branchProjectPath`).
fn is_git_repo(desk: &Desk, asked: Option<&str>) -> Result<bool> {
    match desk.about(asked.filter(|id| !id.is_empty())) {
        Ok(project) => Ok(Path::new(&project.path).join(".git").exists()),
        Err(DeskError::NoProject) => Ok(false),
        Err(error) => Err(error),
    }
}

/// `GIT_LIST_BRANCHES`, for a project without git.
pub fn list_branches(desk: &Desk, asked: git::ListBranches) -> Result<Vec<GitBranchChoice>> {
    if is_git_repo(desk, asked.project_id.as_deref())? {
        return Err(DeskError::NotYet);
    }
    Ok(Vec::new())
}

/// `GIT_RESOLVE_REF`, for a project without git.
pub fn resolve_ref(desk: &Desk, asked: git::ResolveRef) -> Result<GitResolveRefResult> {
    let failed = |reason, error: &str| {
        Ok(GitResolveRefResult::Failed {
            ok: Is,
            reason,
            error: error.to_owned(),
        })
    };
    if js::trim(&asked.r#ref).is_empty() {
        return failed(GitResolveRefFailure::Empty, "Type a branch, tag or commit.");
    }
    if asked.r#ref.encode_utf16().count() > MAX_TYPED_REF_LENGTH {
        return failed(GitResolveRefFailure::NotABase, "Not a branch, tag or commit SHA.");
    }
    if is_git_repo(desk, asked.project_id.as_deref())? {
        return Err(DeskError::NotYet);
    }
    failed(
        GitResolveRefFailure::NotARepo,
        "This project is not a git repository.",
    )
}
