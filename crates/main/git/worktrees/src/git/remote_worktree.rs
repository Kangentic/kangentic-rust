//! `remote-worktree.ts`: how the worktree of a project on another computer is reached.
//!
//! Its repository is there, so its worktree is made there. [`WorktreeManager`] asks for a backend when it is
//! made, and hands it what cannot be done on this disk. The app registers what finds one when it starts.
//!
//! [`WorktreeManager`]: crate::worktree_manager::WorktreeManager

use std::error::Error;
use std::sync::{Arc, PoisonError};

use futures_util::future::BoxFuture;
use kangentic_shared_types::Task;

use crate::error::WorktreeError;
use crate::worktree_manager::{CreationOptions, EnsureWorktreeResult, WorktreeGitConfig};
use crate::worktrees::Worktrees;

/// `WorktreeOwner`: the task a worktree there has to belong to before anything touches it. Two installations
/// can share one folder, and both have a task 5.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeOwner {
    /// The task.
    pub id: String,
    /// The branch on its row. It decides only for a worktree from before they were marked.
    pub branch: Option<String>,
}

/// `worktreeOwnerOf(task)`
#[must_use]
pub fn worktree_owner_of(task: &Task) -> WorktreeOwner {
    WorktreeOwner {
        id: task.id.clone(),
        branch: task.branch_name.clone(),
    }
}

/// `RemoteWorktreeRemoval`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteWorktreeRemoval {
    /// It is gone there.
    Removed,
    /// It is another task's, or nobody can prove it is this one's. That is settled: nothing to try again.
    NotOurs,
    /// Nobody could be asked, or git refused.
    Failed,
}

/// `RemoteWorktreeOwnership`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteWorktreeOwnership {
    /// The task's.
    Ours,
    /// Another's, or not proved.
    NotOurs,
    /// None is there, as that computer says itself.
    Gone,
}

/// What `pendingChanges` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePendingChanges {
    /// How many files a removal would lose.
    pub uncommitted_file_count: u64,
    /// The branch it is on. `None` on none.
    pub current_branch: Option<String>,
}

/// `WorktreeNotOursError`: a start that is refused, because the task's folder is not provably the task's. It is
/// the app saying no, so nothing reports it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct WorktreeNotOursError(String);

impl WorktreeNotOursError {
    /// `error.name`
    pub const NAME: &'static str = "WorktreeNotOursError";

    /// `new WorktreeNotOursError(message)`
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// `isWorktreeNotOurs(error)`: it is one, or what caused it is.
#[must_use]
pub fn is_worktree_not_ours(error: &(dyn Error + 'static)) -> bool {
    let is_one = |error: &(dyn Error + 'static)| {
        let error = error.downcast_ref().map_or(error, WorktreeError::inner);
        error.is::<WorktreeNotOursError>()
    };
    let inner = error.downcast_ref().map_or(error, WorktreeError::inner);
    is_one(inner) || inner.source().is_some_and(is_one)
}

/// What a [`RemoteWorktreeBackend`] answers.
pub type RemoteWorktreeAnswer<'a, T> = BoxFuture<'a, Result<T, WorktreeError>>;

/// `RemoteWorktreeBackend`: the worktrees of one project on another computer. Each path is the one of this
/// computer's stand-in folder.
pub trait RemoteWorktreeBackend: Send + Sync {
    /// `ensureWorktree`: makes a task's worktree there, or says why none is made. It fails with a
    /// [`WorktreeNotOursError`] when the folder the task always had is not the task's there.
    fn ensure_worktree<'a>(
        &'a self,
        task: &'a Task,
        git_config: &'a WorktreeGitConfig,
        options: CreationOptions<'a>,
    ) -> RemoteWorktreeAnswer<'a, EnsureWorktreeResult>;

    /// `removeWorktree`: removes it there, and the stand-in here. One that is not ours loses only the stand-in.
    fn remove_worktree<'a>(
        &'a self,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeRemoval>;

    /// `worktreeOwnership`: whose it is. It marks one that is the task's and has no mark yet.
    fn worktree_ownership<'a>(
        &'a self,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeOwnership>;

    /// `pendingChanges`: what a removal would lose. One that is not the owner's has nothing to lose, and
    /// without an owner every file counts. It fails when nobody there answers, which is never "nothing".
    fn pending_changes<'a>(
        &'a self,
        worktree_path: &'a str,
        owner: Option<&'a WorktreeOwner>,
    ) -> RemoteWorktreeAnswer<'a, RemotePendingChanges>;
}

/// `RemoteWorktreeResolver`: the backend for a project's folder on this computer, or `None` for a project that
/// is here.
pub type RemoteWorktreeResolver =
    Arc<dyn Fn(&str) -> Option<Arc<dyn RemoteWorktreeBackend>> + Send + Sync>;

const MARKER: &str = "/.kangentic/worktrees/";

impl Worktrees {
    /// `setRemoteWorktreeResolver(next)`
    pub fn set_remote_worktree_resolver(&self, next: Option<RemoteWorktreeResolver>) {
        *self
            .remote_resolver()
            .write()
            .unwrap_or_else(PoisonError::into_inner) = next;
    }

    /// `remoteWorktreeBackendFor(projectPath)`
    #[must_use]
    pub fn remote_worktree_backend_for(
        &self,
        project_path: &str,
    ) -> Option<Arc<dyn RemoteWorktreeBackend>> {
        let resolver = self
            .remote_resolver()
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        resolver.and_then(|resolve| resolve(project_path))
    }

    /// `remoteWorktreeBackendForWorktree(worktreePath)`: found from the folder of a worktree alone, which has to
    /// be exactly one below `.kangentic/worktrees`.
    #[must_use]
    pub fn remote_worktree_backend_for_worktree(
        &self,
        worktree_path: &str,
    ) -> Option<Arc<dyn RemoteWorktreeBackend>> {
        let normalized = worktree_path.replace('\\', "/");
        let normalized = normalized.trim_end_matches('/');
        let index = normalized.rfind(MARKER).filter(|index| *index > 0)?;
        let folder = normalized.get(index + MARKER.len()..)?;
        if folder.is_empty() || folder.contains('/') {
            return None;
        }
        // The list of projects has the platform's own separators.
        let project_path = worktree_path.get(..index)?;
        if self.platform().is_windows() {
            self.remote_worktree_backend_for(&project_path.replace('/', "\\"))
        } else {
            self.remote_worktree_backend_for(project_path)
        }
    }
}

/// The cases of `tests/unit/remote-worktrees.test.ts` that are this file's and the manager's. The ones of the
/// script that runs on the other computer belong to `remote-worktrees.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::create::spare_worktree::is_spare_worktree_folder;
    use crate::removal::worktree_removal::WorktreeRemovalOptions;
    use crate::test_support::{
        FakeWorktrees, FaultyDisk, TempFolder, fake_worktrees, fake_worktrees_on, task,
    };
    use crate::worktree_manager::{WorktreeManager, WorktreeSetup};
    use kangentic_agent_common::Platform;
    use std::sync::Mutex;

    /// Notes what it is asked, and answers removals as it is told.
    pub(super) struct FakeBackend {
        asked: Mutex<Vec<String>>,
        removal: RemoteWorktreeRemoval,
    }

    impl FakeBackend {
        fn new(removal: RemoteWorktreeRemoval) -> Arc<Self> {
            Arc::new(Self {
                asked: Mutex::default(),
                removal,
            })
        }

        fn note(&self, line: String) {
            self.asked.lock().unwrap().push(line);
        }

        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl RemoteWorktreeBackend for FakeBackend {
        fn ensure_worktree<'a>(
            &'a self,
            task: &'a Task,
            git_config: &'a WorktreeGitConfig,
            _options: CreationOptions<'a>,
        ) -> RemoteWorktreeAnswer<'a, EnsureWorktreeResult> {
            self.note(format!(
                "ensure {} {}",
                task.title, git_config.default_base_branch
            ));
            Box::pin(async {
                Ok(EnsureWorktreeResult::Skipped(
                    crate::worktree_manager::WorktreeSkip::Reused,
                ))
            })
        }

        fn remove_worktree<'a>(
            &'a self,
            _worktree_path: &'a str,
            owner: &'a WorktreeOwner,
        ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeRemoval> {
            self.note(format!("remove for {}", owner.id));
            let removal = self.removal;
            Box::pin(async move { Ok(removal) })
        }

        fn worktree_ownership<'a>(
            &'a self,
            _worktree_path: &'a str,
            _owner: &'a WorktreeOwner,
        ) -> RemoteWorktreeAnswer<'a, RemoteWorktreeOwnership> {
            Box::pin(async { Ok(RemoteWorktreeOwnership::Ours) })
        }

        fn pending_changes<'a>(
            &'a self,
            _worktree_path: &'a str,
            _owner: Option<&'a WorktreeOwner>,
        ) -> RemoteWorktreeAnswer<'a, RemotePendingChanges> {
            Box::pin(async { Err(WorktreeError::plain("not asked")) })
        }
    }

    #[test]
    fn finds_the_project_of_a_stand_in_folder() {
        for (platform, separator) in [(Platform::Windows, "\\"), (Platform::Linux, "/")] {
            let fake = fake_worktrees_on(platform, FaultyDisk::default());
            let asked = Arc::new(Mutex::new(Vec::new()));
            let seen = Arc::clone(&asked);
            fake.worktrees
                .set_remote_worktree_resolver(Some(Arc::new(move |project| {
                    seen.lock().unwrap().push(project.to_owned());
                    None
                })));
            let under = |rest: &str| format!("/dev/shell/{rest}").replace('/', separator);
            for path in [".kangentic/worktrees/7", ".kangentic/worktrees/7/"] {
                assert!(
                    fake.worktrees
                        .remote_worktree_backend_for_worktree(&under(path))
                        .is_none()
                );
            }
            let project = "/dev/shell".replace('/', separator);
            assert_eq!(*asked.lock().unwrap(), [project.clone(), project]);
            for path in [
                "",
                ".kangentic/worktrees",
                ".kangentic/worktrees/",
                ".kangentic/worktrees/7/src",
            ] {
                assert!(
                    fake.worktrees
                        .remote_worktree_backend_for_worktree(&under(path))
                        .is_none()
                );
            }
            assert_eq!(asked.lock().unwrap().len(), 2);
        }
    }

    #[test]
    fn knows_the_refusal_and_an_error_that_wraps_it() {
        let refusal = WorktreeNotOursError::new("not yours");
        assert!(is_worktree_not_ours(&refusal));
        assert!(is_worktree_not_ours(&WorktreeError::from(refusal.clone())));
        let wrapped = WorktreeError::caused_by("no worktree", WorktreeError::from(refusal));
        assert!(is_worktree_not_ours(&wrapped));
        assert!(!is_worktree_not_ours(&WorktreeError::caused_by(
            "twice", wrapped
        )));
        assert!(!is_worktree_not_ours(&WorktreeError::plain("not yours")));
    }

    struct Remote {
        fake: FakeWorktrees,
        folder: TempFolder,
        backend: Arc<FakeBackend>,
        manager: WorktreeManager,
        told: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Remote {
        async fn new(removal: RemoteWorktreeRemoval) -> Self {
            let fake = fake_worktrees(FaultyDisk::default());
            let (folder, backend) = (TempFolder::new(), FakeBackend::new(removal));
            let found = Arc::clone(&backend);
            fake.worktrees
                .set_remote_worktree_resolver(Some(Arc::new(move |_| {
                    Some(Arc::clone(&found) as Arc<dyn RemoteWorktreeBackend>)
                })));
            let told = Arc::new(Mutex::new(Vec::new()));
            let listener = |word: &'static str| {
                let told = Arc::clone(&told);
                Arc::new(move |_path: String| -> BoxFuture<'static, _> {
                    told.lock().unwrap().push(word);
                    Box::pin(async { Ok(()) })
                })
            };
            fake.worktrees
                .set_worktree_removing_listener(Some(listener("removing")));
            fake.worktrees
                .set_worktree_removed_listener(Some(listener("removed")));
            let manager = fake.worktrees.manager(&folder.path()).await.unwrap();
            Self {
                fake,
                folder,
                backend,
                manager,
                told,
            }
        }

        fn worktree(&self) -> String {
            self.folder.at(".kangentic/worktrees/7")
        }

        fn told(&self) -> Vec<&'static str> {
            std::mem::take(&mut self.told.lock().unwrap())
        }
    }

    fn owned() -> WorktreeRemovalOptions {
        WorktreeRemovalOptions::of(worktree_owner_of(&task(7)))
    }

    #[tokio::test]
    async fn hands_a_creation_over_and_runs_nothing_here() {
        let remote = Remote::new(RemoteWorktreeRemoval::Removed).await;
        let config = WorktreeGitConfig {
            worktrees_enabled: true,
            default_base_branch: "main".to_owned(),
        };
        let ensured = remote
            .manager
            .ensure_worktree(&task(7), &config, CreationOptions::default())
            .await;
        assert!(matches!(ensured, Ok(EnsureWorktreeResult::Skipped(_))));
        assert_eq!(remote.backend.asked(), ["ensure Fix the login main"]);
        // It always waits for its turn, also where a project here would know at once that it gets no worktree.
        assert_eq!(remote.manager.skip_out_of_turn(&task(7), false).await, None);

        remote.folder.write("shared.txt", "text");
        let setup = WorktreeSetup {
            copy_files: vec!["shared.txt".to_owned()],
            init_script: Some("exit 1".to_owned()),
            ..WorktreeSetup::default()
        };
        remote.folder.make_folder(".kangentic/worktrees/7");
        let worktree = remote.worktree();
        remote
            .manager
            .set_up_worktree(&worktree, &setup, CreationOptions::default())
            .await
            .unwrap();
        assert!(remote.folder.names_in(".kangentic/worktrees/7").is_empty());
    }

    #[tokio::test]
    async fn hands_a_removal_over_and_tells_the_listeners_around_it() {
        for removal in [
            RemoteWorktreeRemoval::Removed,
            RemoteWorktreeRemoval::NotOurs,
        ] {
            let remote = Remote::new(removal).await;
            assert!(
                remote
                    .manager
                    .remove_worktree(&remote.worktree(), &owned())
                    .await
                    .unwrap()
            );
            assert!(
                remote
                    .manager
                    .move_worktree_aside(&remote.worktree(), &owned())
                    .await
                    .unwrap()
            );
            assert_eq!(
                remote.told(),
                ["removing", "removed", "removing", "removed"]
            );
            assert_eq!(remote.backend.asked().len(), 2);
        }
        let remote = Remote::new(RemoteWorktreeRemoval::Failed).await;
        assert!(
            !remote
                .manager
                .remove_worktree(&remote.worktree(), &owned())
                .await
                .unwrap()
        );
        assert_eq!(remote.told(), ["removing"]);
    }

    #[tokio::test]
    async fn asks_nothing_for_a_path_outside_one_in_creation_or_one_nobody_owns() {
        let remote = Remote::new(RemoteWorktreeRemoval::Removed).await;
        let (manager, worktree) = (&remote.manager, remote.worktree());
        manager
            .remove_worktree(&remote.folder.path(), &owned())
            .await
            .unwrap_err();
        assert!(
            !manager
                .remove_worktree(&worktree, &WorktreeRemovalOptions::default())
                .await
                .unwrap()
        );

        let hold = remote
            .fake
            .worktrees
            .try_hold_worktree_creation(&worktree)
            .unwrap();
        assert!(!manager.remove_worktree(&worktree, &owned()).await.unwrap());
        assert!(
            !manager
                .move_worktree_aside(&worktree, &owned())
                .await
                .unwrap()
        );
        assert!(remote.backend.asked().is_empty());
        assert!(remote.told().is_empty());
        let own = WorktreeRemovalOptions {
            own_creation: true,
            ..owned()
        };
        assert!(manager.remove_worktree(&worktree, &own).await.unwrap());
        drop(hold);
        assert!(!is_spare_worktree_folder("7"));
    }

    #[test]
    fn asks_for_a_project_in_the_words_of_its_platform() {
        let asked_for = |platform, path: &str| {
            let fake = fake_worktrees_on(platform, FaultyDisk::default());
            let asked = Arc::new(Mutex::new(Vec::new()));
            let seen = Arc::clone(&asked);
            fake.worktrees
                .set_remote_worktree_resolver(Some(Arc::new(move |project| {
                    seen.lock().unwrap().push(project.to_owned());
                    None
                })));
            assert!(
                fake.worktrees
                    .remote_worktree_backend_for_worktree(path)
                    .is_none()
            );
            std::mem::take(&mut *asked.lock().unwrap())
        };
        let mixed = "C:\\dev/shell/.kangentic\\worktrees/7";
        assert_eq!(asked_for(Platform::Windows, mixed), ["C:\\dev\\shell"]);
        assert_eq!(asked_for(Platform::Linux, mixed), ["C:\\dev/shell"]);
        // A worktree in no project.
        assert!(asked_for(Platform::Linux, "/.kangentic/worktrees/7").is_empty());
    }
}
