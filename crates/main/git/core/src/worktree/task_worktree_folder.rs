//! `task-worktree-folder.ts`: which folder a task's worktree is in, or was in under an older rule.

use indexmap::IndexSet;
use kangentic_agent_common::Platform;
use kangentic_db_repositories::{RepositoryError, TaskRepository};
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::{
    SLUG_LENGTH, compute_auto_branch_name, has_auto_branch_shape, slugify,
};
use kangentic_shared_types::Task;

use crate::worktree::worktree_folder::{worktree_folder_from_path, worktree_folder_under_root};

/// `worktreesRootFor(projectPath)`
#[must_use]
pub fn worktrees_root_for(project_path: &str, platform: Platform) -> String {
    platform.join(&[project_path, ".kangentic", "worktrees"])
}

/// `taskWorktreeFolderFor(task)`
#[must_use]
pub fn task_worktree_folder_for(task: &Task) -> String {
    task.worktree_folder
        .clone()
        .or_else(|| worktree_folder_from_path(task.worktree_path.as_deref()))
        .unwrap_or_else(|| task.display_id.to_string())
}

/// `taskWorktreePathFor(task, projectPath)`
#[must_use]
pub fn task_worktree_path_for(task: &Task, project_path: &str, platform: Platform) -> String {
    platform.join(&[
        &worktrees_root_for(project_path, platform),
        &task_worktree_folder_for(task),
    ])
}

/// `numberTakenFolderFor(task)`: the folder when one with the task's number is there already.
#[must_use]
pub fn number_taken_folder_for(task: &Task) -> String {
    format!("{}-{}", task.display_id, js::first_units(&task.id, 8))
}

/// `isKangenticWorktreeFolder(folderName)`: whether the app gives a task's worktree such a name. It is
/// `<number>`, `<number>-<id>`, or the older `<title>-<id>`, where a branch named by hand kept its capitals.
///
/// The cleanup moves away only what has such a name, or is no checkout. So a new kind of name joins here, and a
/// looser [`has_auto_branch_shape`] makes it move more. That one wants a letter in the id, or somebody's
/// `spike-20261230` would count as the app's. The 2% of older folders whose id is all digits count as somebody's.
#[must_use]
pub fn is_kangentic_worktree_folder(folder_name: &str) -> bool {
    let (number, id) = folder_name
        .split_once('-')
        .map_or((folder_name, None), |(number, id)| (number, Some(id)));
    let is_hex = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    let is_numbered = !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && id.is_none_or(|id| id.len() == 8 && id.bytes().all(is_hex));
    is_numbered
        || folder_name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && has_auto_branch_shape(folder_name)
}

/// `prepareWorktreeFolder(task, tasks, projectPath)`: pins the folder an older version gave the task, which
/// only its last session still names.
pub fn prepare_worktree_folder(
    task: &mut Task,
    tasks: &TaskRepository<'_>,
    project_path: &str,
    platform: Platform,
) -> Result<(), RepositoryError> {
    let is_set = |value: &Option<String>| value.as_ref().is_some_and(|value| !value.is_empty());
    if is_set(&task.worktree_folder) || is_set(&task.worktree_path) {
        return Ok(());
    }
    let root = worktrees_root_for(project_path, platform);
    let folder_of = |root: &str, cwd: &str| worktree_folder_under_root(root, Some(cwd), platform);
    let recovered = tasks.recover_legacy_worktree_folder(&task.id, &root, &folder_of)?;
    if let Some(folder) = recovered.filter(|folder| !folder.is_empty()) {
        task.worktree_folder = Some(folder);
    }
    Ok(())
}

/// `legacyAutoBranchNameFor(task)`
#[must_use]
pub fn legacy_auto_branch_name_for(task: &Task) -> String {
    let slug = slugify(&task.title, SLUG_LENGTH);
    let slug = if slug.is_empty() { "task" } else { &slug };
    compute_auto_branch_name(slug, js::first_units(&task.id, 8))
}

/// `candidateWorktreePathsFor(task, projectPath)`: everywhere its worktree can be, the likeliest first.
#[must_use]
pub fn candidate_worktree_paths_for(
    task: &Task,
    project_path: &str,
    platform: Platform,
) -> Vec<String> {
    let worktrees_root = worktrees_root_for(project_path, platform);
    let filled = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
    let has_number = task.display_id.as_i64().is_some_and(|number| number > 0);
    let folders = filled(&task.worktree_folder)
        .into_iter()
        .chain(has_number.then(|| task.display_id.to_string()))
        .chain(has_number.then(|| number_taken_folder_for(task)))
        .chain([legacy_auto_branch_name_for(task)]);
    let candidates: IndexSet<String> = filled(&task.worktree_path)
        .into_iter()
        .chain(folders.map(|folder| platform.join(&[&worktrees_root, &folder])))
        .collect();
    candidates.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_database::{SystemStamps, project_in_memory};
    use kangentic_port_fixtures::load;
    use kangentic_shared_types::TaskCreateInput;
    use rusqlite::Connection;
    use serde_json::{Value, json};

    /// A new task in a database of its own.
    fn stored_task(connection: &Connection) -> Task {
        let swimlane_id: String = connection
            .query_row("SELECT id FROM swimlanes LIMIT 1", [], |row| row.get(0))
            .unwrap();
        let input = json!({ "title": "DNS Setup", "description": "", "swimlane_id": swimlane_id });
        let input: TaskCreateInput = serde_json::from_value(input).unwrap();
        TaskRepository::new(connection, &SystemStamps)
            .create(input)
            .unwrap()
    }

    #[test]
    fn names_the_folders_of_a_task() {
        let stored =
            serde_json::to_value(stored_task(&project_in_memory(&SystemStamps).unwrap())).unwrap();
        for (fixture, platform) in [
            ("task-folders-win32", Platform::Windows),
            ("task-folders-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let mut task = stored.clone();
                for (key, value) in case.argument::<Value>(0).as_object().unwrap() {
                    task[key.as_str()] = value.clone();
                }
                let task: Task = serde_json::from_value(task).unwrap();
                let project: String = case.argument(1);
                case.assert_returns(&json!({
                    "root": worktrees_root_for(&project, platform),
                    "folder": task_worktree_folder_for(&task),
                    "path": task_worktree_path_for(&task, &project, platform),
                    "numberTaken": number_taken_folder_for(&task),
                    "legacyName": legacy_auto_branch_name_for(&task),
                    "candidates": candidate_worktree_paths_for(&task, &project, platform),
                }));
            }
        }
    }

    #[test]
    fn knows_the_names_the_app_gives_a_worktree() {
        for case in load(
            env!("CARGO_MANIFEST_DIR"),
            "newer/is-kangentic-worktree-folder",
        ) {
            case.assert_returns(&is_kangentic_worktree_folder(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn recovers_the_folder_an_older_version_used_and_never_replaces_a_known_one() {
        let connection = project_in_memory(&SystemStamps).unwrap();
        let mut task = stored_task(&connection);
        let tasks = TaskRepository::new(&connection, &SystemStamps);
        let prepare = |task: &mut Task| {
            prepare_worktree_folder(task, &tasks, "/p", Platform::Linux).unwrap();
            task.worktree_folder.clone()
        };
        assert_eq!(prepare(&mut task), None);
        connection
            .execute(
                "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at)
                 VALUES ('s', ?1, 'claude', '', '/p/.kangentic/worktrees/dns-setup-aaaa1111', '2026-01-01T00:00:00.000Z')",
                [&task.id],
            )
            .unwrap();
        let mut has_path = task.clone();
        has_path.worktree_path = Some("/p/.kangentic/worktrees/other".to_owned());
        assert_eq!(prepare(&mut has_path), None);
        let mut has_folder = task.clone();
        has_folder.worktree_folder = Some("pinned".to_owned());
        assert_eq!(prepare(&mut has_folder).as_deref(), Some("pinned"));
        assert_eq!(prepare(&mut task).as_deref(), Some("dns-setup-aaaa1111"));
        // A task whose sessions cannot be read gets no other folder.
        connection.execute("DROP TABLE sessions", []).unwrap();
        task.worktree_folder = None;
        let failed = prepare_worktree_folder(&mut task, &tasks, "/p", Platform::Linux);
        assert!(failed.is_err() && task.worktree_folder.is_none());
    }
}
