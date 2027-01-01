//! When the check that a folder is a test project asks the disk.
//!
//! The check follows links, so it opens the folder, and on a busy computer that was seen to take 6 s. For a message of a
//! page it is made on another thread while the message waits for its turn, and the core's thread goes on with other work.
//! What was accepted counts for that one message. A folder that was refused, or that nobody expected, is asked for on the
//! core's thread, where the message then fails as it always did.
//!
//! Work that no message asked for has it checked once in each turn of the thread. On a thread without turns the disk is
//! asked each time.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use futures_util::future::LocalBoxFuture;
use kangentic_config::config::AppPaths;
use kangentic_ipc_task_lifecycle::app::OpenProject as _;
use kangentic_run_guard::RunRefused;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::diagnostics::stretches;
use crate::paths::{Allowed, check_paths, names_a_path};
use crate::shared::AppProjects;

type Folders = HashSet<PathBuf>;

/// The names of the messages that asked for the folder of a project which they do not name. The next one of that name has it
/// looked at ahead.
#[derive(Clone, Default)]
struct Asking(Arc<Mutex<HashSet<&'static str>>>);

impl Asking {
    fn has(&self, name: &str) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(name)
    }

    fn add(&self, name: &'static str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name);
    }
}

/// A message, from when its turn comes until it has its answer.
struct Running {
    name: &'static str,
    accepted: RefCell<Folders>,
    asking: Asking,
}

thread_local! {
    /// The message that this thread works for.
    static RUNNING: RefCell<Option<Rc<Running>>> = const { RefCell::new(None) };
    /// The folders that passed the check in this turn of the thread, for work of no message.
    static OF_TURN: RefCell<(u64, Folders)> = RefCell::default();
}

/// Refuses a folder outside the test projects.
pub fn check(paths: &AppPaths, folder: &Path) -> Result<(), RunRefused> {
    if let Some(running) = RUNNING.with_borrow(Clone::clone) {
        if !running.accepted.borrow().contains(folder) {
            paths.check_project(folder)?;
            running.accepted.borrow_mut().insert(folder.to_path_buf());
            running.asking.add(running.name);
            #[cfg(test)]
            seen::asked(running.name);
        }
        return Ok(());
    }
    let Some(turn) = stretches::turn_now() else {
        return paths.check_project(folder).map(drop);
    };
    let is_known = OF_TURN.with_borrow(|(of, folders)| *of == turn && folders.contains(folder));
    if !is_known {
        paths.check_project(folder)?;
        OF_TURN.with_borrow_mut(|(of, folders)| {
            if *of != turn {
                folders.clear();
                *of = turn;
            }
            folders.insert(folder.to_path_buf());
        });
    }
    Ok(())
}

/// Works for a message until it is dropped.
struct During(Option<Rc<Running>>);

impl During {
    fn new(running: &Rc<Running>) -> Self {
        Self(RUNNING.replace(Some(Rc::clone(running))))
    }
}

impl Drop for During {
    fn drop(&mut self) {
        RUNNING.set(self.0.take());
    }
}

/// Looks at the folders of a message before its turn.
#[derive(Clone)]
pub struct LooksAhead {
    paths: AppPaths,
    projects: AppProjects,
    runtime: Handle,
    asking: Asking,
}

impl LooksAhead {
    pub fn new(projects: AppProjects, runtime: Handle) -> Self {
        Self {
            paths: projects.databases.paths().clone(),
            projects,
            runtime,
            asking: Asking::default(),
        }
    }

    /// Begins to look, for a message that names a folder or works in one.
    pub fn look(&self, name: &'static str, asked: Option<&Arc<Value>>) -> OfMessage {
        let works_in_one = self.asking.has(name);
        let asked = asked.filter(|asked| works_in_one || names_a_path(asked));
        let looking = asked.map(|asked| {
            let (this, asked) = (self.clone(), Arc::clone(asked));
            self.runtime.spawn_blocking(move || {
                let running = Rc::new(Running {
                    name,
                    accepted: RefCell::default(),
                    asking: Asking::default(),
                });
                let during = During::new(&running);
                // The core's thread says what is refused, and knows whether there are hosts.
                let allowed = Allowed {
                    paths: &this.paths,
                    has_hosts: false,
                };
                // What it refuses is told by the core's thread. Here it only reads ahead.
                let _ = check_paths(allowed, name, &asked);
                if let Some(folder) = this.folder_of(name, &asked).filter(|_| works_in_one) {
                    // As above.
                    let _ = check(&this.paths, Path::new(&folder));
                }
                drop(during);
                running.accepted.take()
            })
        });
        OfMessage {
            looking,
            asking: self.asking.clone(),
        }
    }

    /// The folder of the project that a message is about, which is the open one when it names none.
    fn folder_of(&self, name: &str, asked: &Value) -> Option<String> {
        let field = if name.starts_with("project:") {
            "id"
        } else {
            "projectId"
        };
        let named = asked.get(field).and_then(Value::as_str);
        match named.filter(|id| self.projects.open.id().as_deref() != Some(*id)) {
            Some(id) => {
                let project = self.projects.rows(|projects| projects.get_by_id(id));
                Some(project.ok()??.path)
            }
            None => self.projects.open.path(),
        }
    }
}

/// What is known of the folders of a message that waits for its turn.
pub struct OfMessage {
    looking: Option<JoinHandle<Folders>>,
    asking: Asking,
}

/// A message whose turn has come.
pub struct Checked(Rc<Running>);

impl OfMessage {
    /// Waits for the look at its folders.
    pub async fn checked(self, name: &'static str) -> Checked {
        let accepted = match self.looking {
            // Without an answer all of it is asked for on the core's thread.
            Some(looking) => looking.await.unwrap_or_default(),
            None => Folders::default(),
        };
        Checked(Rc::new(Running {
            name,
            accepted: RefCell::new(accepted),
            asking: self.asking,
        }))
    }
}

impl Checked {
    /// Does a part of the message's work.
    pub fn part<T>(&self, work: impl FnOnce() -> T) -> T {
        let _during = During::new(&self.0);
        work()
    }

    /// The rest of the message's work, whenever it goes on.
    pub fn rest(self, mut rest: LocalBoxFuture<'static, ()>) -> LocalBoxFuture<'static, ()> {
        Box::pin(std::future::poll_fn(move |context| {
            self.part(|| rest.as_mut().poll(context))
        }))
    }
}

/// The messages that had to ask the disk on the core's thread, for a test.
#[cfg(test)]
pub mod seen {
    use std::cell::RefCell;

    thread_local! {
        static ASKED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn asked(name: &'static str) {
        ASKED.with_borrow_mut(|asked| asked.push(name));
    }

    /// Those of the thread that asks since it asked before.
    pub fn take() -> Vec<&'static str> {
        ASKED.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_run_guard::RunGuard;

    use crate::desk::app_paths;
    use crate::paths::tests::link;

    fn message(accepted: Folders) -> Checked {
        Checked(Rc::new(Running {
            name: "a test",
            accepted: RefCell::new(accepted),
            asking: Asking::default(),
        }))
    }

    /// The app's folders, a project's and one outside of the test projects.
    fn folders(home: &Path) -> (AppPaths, PathBuf, PathBuf) {
        let guard = RunGuard::new(&home.join("data")).unwrap();
        let (folder, outside) = (guard.test_projects_dir().join("one"), home.join("real"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        (app_paths(&guard).unwrap(), folder, outside)
    }

    // runs-here: it only looks at paths in a temporary folder.
    #[test]
    fn work_of_no_message_is_checked_in_each_turn() {
        let home = tempfile::tempdir().unwrap();
        let (paths, folder, outside) = folders(home.path());
        stretches::turn(|| {
            check(&paths, &folder).unwrap();
            std::fs::remove_dir(&folder).unwrap();
            link(&outside, &folder);
            check(&paths, &folder).unwrap();
            check(&paths, &outside).unwrap_err();
        });
        stretches::turn(|| {
            check(&paths, &folder).unwrap_err();
            check(&paths, &folder).unwrap_err();
        });
    }

    // runs-here: it only looks at paths in a temporary folder.
    #[test]
    fn what_was_accepted_counts_for_one_message() {
        let home = tempfile::tempdir().unwrap();
        let (paths, folder, outside) = folders(home.path());
        let first = message(Folders::default());
        first.part(|| check(&paths, &folder)).unwrap();
        // Now the same path leads out of the test projects.
        std::fs::remove_dir(&folder).unwrap();
        link(&outside, &folder);
        first.part(|| check(&paths, &folder)).unwrap();
        let next = message(Folders::default());
        next.part(|| check(&paths, &folder)).unwrap_err();
        next.part(|| check(&paths, &folder)).unwrap_err();
        assert!(
            next.0.accepted.borrow().is_empty(),
            "a refusal is not remembered"
        );
        check(&paths, &folder).unwrap_err();

        assert_eq!(seen::take(), ["a test"]);
        message(Folders::from([outside.clone()]))
            .part(|| check(&paths, &outside))
            .unwrap();
        assert!(seen::take().is_empty(), "it was looked at ahead");
    }
}
