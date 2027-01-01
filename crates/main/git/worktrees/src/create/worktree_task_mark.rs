//! `worktree-task-mark.ts`: the task a worktree was made for, when its folder says so. Two installations can
//! share a folder, and both have a task 5.

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::git_file_pointer::git_dir_pointer_in;
use kangentic_git_core::error::PlainError;
use kangentic_git_core::worktree::task_worktree_folder::{
    number_taken_folder_for, task_worktree_path_for,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Task;

use crate::disk::{DiskError, DiskResult, WorktreeDisk};
use crate::error::WorktreeError;
use crate::worktrees::Worktrees;

/// `TASK_MARK_FILE`
pub const TASK_MARK_FILE: &str = "kangentic-task";

fn text_if_present(disk: &dyn WorktreeDisk, path: &str) -> DiskResult<Option<String>> {
    match disk.read_utf8(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.is("ENOENT") || error.is("ENOTDIR") => Ok(None),
        Err(error) => Err(error),
    }
}

/// `isOtherSystemsPath(gitDirectory, platform)`
fn is_other_systems_path(git_directory: &str, platform: Platform) -> bool {
    let bytes = git_directory.as_bytes();
    if platform.is_windows() {
        return bytes.first() == Some(&b'/') && bytes.get(1).is_some_and(|byte| *byte != b'/')
            || git_directory == "/";
    }
    matches!(bytes, [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

fn git_admin_folder_of(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    worktree_path: &str,
) -> Result<Option<String>, WorktreeError> {
    let dot_git = platform.join(&[worktree_path, ".git"]);
    let contents = match text_if_present(disk, &dot_git) {
        Ok(contents) => contents.unwrap_or_default(),
        Err(error) if error.is("EISDIR") => return Ok(Some(dot_git)),
        Err(error) => return Err(error.into()),
    };
    let Some(git_directory) = git_dir_pointer_in(&contents) else {
        return Ok(None);
    };
    if is_other_systems_path(git_directory, platform) {
        return Err(PlainError::new(
            "its .git file names a folder in another operating system's form",
        )
        .into());
    }
    Ok(Some(platform.resolve(&[worktree_path, git_directory])))
}

/// `readTaskMark(worktreePath, platform)`. It reads files, and runs no git. It blocks.
///
/// # Errors
/// When a mark may be there and cannot be read, which a sweep has to take for another task's.
pub fn read_task_mark(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    worktree_path: &str,
) -> Result<Option<String>, WorktreeError> {
    let Some(admin_folder) = git_admin_folder_of(disk, platform, worktree_path)? else {
        return Ok(None);
    };
    let mark = text_if_present(disk, &platform.join(&[&admin_folder, TASK_MARK_FILE]))
        .map_err(|error: DiskError| WorktreeError::from(error))?;
    let mark = mark.map(|text| js::trim(&text).to_owned());
    Ok(mark.filter(|text| !text.is_empty()))
}

impl Worktrees {
    /// `isMarkedForAnotherTask(worktreePath, taskId)`. A mark that cannot be read counts as another task's.
    pub async fn is_marked_for_another_task(&self, worktree_path: &str, task_id: &str) -> bool {
        let platform = self.platform();
        let path = worktree_path.to_owned();
        let mark = self
            .on_disk(move |disk| read_task_mark(disk, platform, &path))
            .await;
        match mark {
            Ok(mark) => mark.is_some_and(|mark| mark != task_id),
            Err(error) => {
                let name = platform.basename(worktree_path);
                tracing::warn!(
                    "[WORKTREE] Left {name} alone: its task mark could not be read: {error}"
                );
                true
            }
        }
    }

    /// `avoidFolderOfAnotherTask(task, projectPath)`: gives a task without a folder one of its own, when the one
    /// with its number is another installation's.
    pub async fn avoid_folder_of_another_task(&self, task: &mut Task, project_path: &str) {
        let is_set = |value: &Option<String>| value.as_ref().is_some_and(|value| !value.is_empty());
        if is_set(&task.worktree_folder) || is_set(&task.worktree_path) {
            return;
        }
        let path = task_worktree_path_for(task, project_path, self.platform());
        if !self.is_marked_for_another_task(&path, &task.id).await {
            return;
        }
        let folder = number_taken_folder_for(task);
        let id = js::first_units(&task.id, 8);
        tracing::info!(
            "[WORKTREE] Task {id} takes {folder}: {} is not its own",
            task.display_id
        );
        task.worktree_folder = Some(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FaultyDisk, TempFolder, fake_worktrees, task};
    use kangentic_agent_common::files::SystemFiles;

    const OTHER: &str = "ffff9999-0000-4000-8000-000000000000";

    fn mark_of(folder: &TempFolder, platform: Platform) -> Result<Option<String>, String> {
        read_task_mark(&SystemFiles, platform, &folder.at("tree"))
            .map_err(|error| error.to_string())
    }

    #[test]
    fn reads_the_mark_beside_the_worktrees_git_files() {
        let folder = TempFolder::new();
        let platform = Platform::current();
        assert_eq!(mark_of(&folder, platform), Ok(None));
        folder.write("tree/.git", "no pointer");
        assert_eq!(mark_of(&folder, platform), Ok(None));
        folder.write("tree/.git", "gitdir: ../admin\n");
        assert_eq!(mark_of(&folder, platform), Ok(None));
        folder.write("admin/kangentic-task", "\n");
        assert_eq!(mark_of(&folder, platform), Ok(None));
        folder.write("admin/kangentic-task", "task-1\r\n");
        assert_eq!(mark_of(&folder, platform), Ok(Some("task-1".to_owned())));
        // A clone of its own, whose `.git` is a folder.
        folder.write("clone/.git/kangentic-task", "task-2");
        let mark = read_task_mark(&SystemFiles, platform, &folder.at("clone")).unwrap();
        assert_eq!(mark.as_deref(), Some("task-2"));
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        let folder = TempFolder::new();
        folder.write("tree/.git", "gitdir: ../admin\n");
        folder.make_folder("admin/kangentic-task");
        assert!(
            mark_of(&folder, Platform::current())
                .unwrap_err()
                .contains("EISDIR")
        );
        let foreign =
            Err("its .git file names a folder in another operating system's form".to_owned());
        folder.write("tree/.git", "gitdir: /home/dev/repo/.git/worktrees/5\n");
        // The disk is the real one, and only Windows has a file at a path joined with a backslash.
        if cfg!(windows) {
            assert_eq!(mark_of(&folder, Platform::Windows), foreign);
        }
        folder.write("tree/.git", "gitdir: C:/repo/.git/worktrees/5\n");
        assert_eq!(mark_of(&folder, Platform::Linux), foreign);
    }

    /// Not that there is no mark, because then the folder could go to another task.
    #[test]
    fn a_git_file_that_is_shut_is_an_error() {
        let folder = TempFolder::new();
        folder.write("tree/.git", "gitdir: ../admin\n");
        let disk = FaultyDisk::default();
        disk.fail_always("read", ".git", "EPERM");
        let read = read_task_mark(&disk, Platform::current(), &folder.at("tree"));
        assert!(read.unwrap_err().to_string().starts_with("EPERM"));
    }

    #[test]
    fn tells_the_paths_of_two_systems_apart() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "other-systems-path")
        {
            let platform = if case.argument::<String>(1) == "win32" {
                Platform::Windows
            } else {
                Platform::Linux
            };
            case.assert_returns(&is_other_systems_path(
                &case.argument::<String>(0),
                platform,
            ));
        }
    }

    #[tokio::test]
    async fn a_new_task_leaves_a_folder_of_another_task_alone() {
        let project = TempFolder::new();
        let fake = fake_worktrees(FaultyDisk::default());
        let tree = |number: u32| format!(".kangentic/worktrees/{number}");
        let mut taken = task(5);
        fake.worktrees
            .avoid_folder_of_another_task(&mut taken, &project.path())
            .await;
        assert_eq!(taken.worktree_folder, None);
        project.write(&format!("{}/.git/kangentic-task", tree(5)), OTHER);
        let mut placed = task(5);
        placed.worktree_path = Some(project.at("elsewhere"));
        for task in [&mut taken, &mut placed] {
            fake.worktrees
                .avoid_folder_of_another_task(task, &project.path())
                .await;
        }
        assert_eq!(taken.worktree_folder.as_deref(), Some("5-aaaa1111"));
        assert_eq!(placed.worktree_folder, None);
        // Its own mark is no reason to move.
        project.write(&format!("{}/.git/kangentic-task", tree(6)), &task(6).id);
        let own = project.at(&tree(6));
        assert!(
            !fake
                .worktrees
                .is_marked_for_another_task(&own, &task(6).id)
                .await
        );
        // One that cannot be read is.
        project.make_folder(&format!("{}/.git/kangentic-task", tree(7)));
        let unreadable = project.at(&tree(7));
        assert!(
            fake.worktrees
                .is_marked_for_another_task(&unreadable, "a")
                .await
        );
    }

    #[tokio::test]
    async fn a_task_keeps_the_folder_it_has() {
        let project = TempFolder::new();
        let fake = fake_worktrees(FaultyDisk::default());
        for folder in ["5", "fix-the-login-1a2b"] {
            project.write(
                &format!(".kangentic/worktrees/{folder}/.git/kangentic-task"),
                OTHER,
            );
        }
        let mut task = task(5);
        task.worktree_folder = Some("fix-the-login-1a2b".to_owned());
        fake.worktrees
            .avoid_folder_of_another_task(&mut task, &project.path())
            .await;
        assert_eq!(task.worktree_folder.as_deref(), Some("fix-the-login-1a2b"));
    }
}
