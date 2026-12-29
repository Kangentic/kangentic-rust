//! `project-roots.ts`: every project folder this run has known, so that an error report can take their names
//! out.
//!
//! A project's repository folder is kept too when it is another one, because git names it in its own errors.
//! Nothing is ever dropped: a report sent after a project moved or was deleted can still hold its old path.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::thread;

use indexmap::IndexSet;

use crate::files::{EntryKind, Files};
use crate::shared::git_file_pointer::git_dir_pointer_in;
use crate::{Platform, lock};
use kangentic_shared_domain::js;

/// The folders known so far, and the ones still to look up.
#[derive(Clone)]
pub struct ProjectRoots {
    files: Arc<dyn Files>,
    platform: Platform,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    roots: IndexSet<String>,
    looked_up: HashSet<String>,
    waiting: VecDeque<String>,
    looking: bool,
}

impl ProjectRoots {
    /// An empty list.
    #[must_use]
    pub fn new(files: Arc<dyn Files>, platform: Platform) -> Self {
        Self {
            files,
            platform,
            state: Arc::default(),
        }
    }

    /// `rememberProjectRoots(paths)`. The folders themselves are known when this returns. Their repositories
    /// follow, looked up on a thread of their own, one at a time, because a folder on a network share that is
    /// gone holds its thread until the share times out.
    pub fn remember_project_roots<I: AsRef<str>>(&self, paths: impl IntoIterator<Item = I>) {
        let mut state = lock(&self.state);
        for path in paths {
            let path = path.as_ref();
            if path.is_empty() {
                continue;
            }
            state.roots.insert(path.to_owned());
            if self.platform.is_absolute(path) && state.looked_up.insert(path.to_owned()) {
                state.waiting.push_back(path.to_owned());
            }
        }
        if state.looking || state.waiting.is_empty() {
            return;
        }
        let list = self.clone();
        // When no thread can start, the project's own folders are known all the same.
        let started = thread::Builder::new()
            .name("project-roots".to_owned())
            .spawn(move || list.look_up_waiting());
        state.looking = started.is_ok();
    }

    /// `knownProjectRoots()`, in the order they became known.
    #[must_use]
    pub fn known_project_roots(&self) -> Vec<String> {
        lock(&self.state).roots.iter().cloned().collect()
    }

    fn look_up_waiting(&self) {
        loop {
            let mut state = lock(&self.state);
            let Some(project) = state.waiting.pop_front() else {
                state.looking = false;
                return;
            };
            drop(state);
            // A folder that cannot be read leaves the project's own root, which is already known.
            if let Ok(folders) = self.repository_folders_of(&project) {
                lock(&self.state).roots.extend(folders);
            }
        }
    }

    /// The nearest folder at or above the project that holds `.git`, and for a `.git` file the repository it
    /// points into.
    fn repository_folders_of(&self, project_path: &str) -> std::io::Result<Vec<String>> {
        let mut directory = self.platform.resolve(&[project_path]);
        loop {
            let dot_git = self.platform.join(&[&directory, ".git"]);
            match self.files.stat(&dot_git).map(|stat| stat.kind) {
                Ok(EntryKind::Directory) => return Ok(vec![directory]),
                Ok(EntryKind::File) => {
                    let contents = self.files.read_text(&dot_git)?;
                    let repository = self.repository_from_git_file(&directory, &contents);
                    return Ok([directory].into_iter().chain(repository).collect());
                }
                // There is none here, or nobody may look at it. The folder above is tried next.
                Ok(_) | Err(_) => {}
            }
            let parent = self.platform.dirname(&directory);
            if parent == directory {
                return Ok(Vec::new());
            }
            directory = parent;
        }
    }

    /// A linked worktree's `commondir` file names the shared git folder, and a submodule's folder is inside
    /// its parent's. What git names in an error is the folder above that `.git`, or the shared folder itself
    /// when there is no `.git` in its path.
    fn repository_from_git_file(&self, directory: &str, contents: &str) -> Option<String> {
        let pointer = git_dir_pointer_in(contents)?;
        let git_directory = self.platform.resolve(&[directory, pointer]);
        let common_file = self.platform.join(&[&git_directory, "commondir"]);
        let common_directory = match self.files.read_text(&common_file) {
            Ok(line) if !line.is_empty() => {
                self.platform.resolve(&[&git_directory, js::trim(&line)])
            }
            _ => git_directory,
        };
        let segments: Vec<&str> = common_directory.split(['\\', '/']).collect();
        let Some(dot_git) = segments.iter().rposition(|segment| *segment == ".git") else {
            return Some(common_directory);
        };
        let repository = segments[..dot_git].join(self.platform.separator());
        (!repository.is_empty()).then_some(repository)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::MemoryFiles;

    fn settle(list: &ProjectRoots) {
        while lock(&list.state).looking {
            thread::yield_now();
        }
    }

    #[test]
    fn learns_the_folders_and_their_repositories_as_the_original() {
        for platform in [Platform::Windows, Platform::Linux] {
            let fixture = format!("project-roots-{platform}");
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), &fixture) {
                let list = ProjectRoots::new(Arc::new(MemoryFiles::new(case.files())), platform);
                list.remember_project_roots(case.argument::<Vec<String>>(0));
                settle(&list);
                case.assert_returns(&list.known_project_roots());
            }
        }
    }

    #[test]
    fn looks_a_folder_up_once_and_a_relative_one_never() {
        let files = Arc::new(MemoryFiles::new(
            &[("/work/.git/HEAD".to_owned(), String::new())].into(),
        ));
        let list = ProjectRoots::new(files.clone(), Platform::Linux);
        list.remember_project_roots(["relative/app"]);
        settle(&list);
        assert!(files.asked().is_empty());
        list.remember_project_roots(["/work/app", "/work/app"]);
        settle(&list);
        list.remember_project_roots(["/work/app"]);
        settle(&list);
        assert_eq!(files.asked(), ["/work/app/.git", "/work/.git"]);
        assert_eq!(
            list.known_project_roots(),
            ["relative/app", "/work/app", "/work"]
        );
    }

    #[test]
    fn goes_on_after_a_lookup_that_fails() {
        let files = MemoryFiles::new(
            &[
                (
                    "/broken/.git".to_owned(),
                    "gitdir: /other/.git/worktrees/a".to_owned(),
                ),
                ("/work/.git/HEAD".to_owned(), String::new()),
            ]
            .into(),
        );
        files.refuse_to_read("/broken/.git");
        let list = ProjectRoots::new(Arc::new(files), Platform::Linux);
        list.remember_project_roots(["/broken", "/work/app"]);
        settle(&list);
        assert_eq!(
            list.known_project_roots(),
            ["/broken", "/work/app", "/work"]
        );
    }
}
