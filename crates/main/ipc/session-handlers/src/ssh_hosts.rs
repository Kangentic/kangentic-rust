//! `ssh-hosts.ts`: what the SSH settings do to the projects of a host.
//!
//! The messages themselves, `SSH_*`, are methods of [`SshHostAdmin`] and need nothing of this crate. The app has one
//! only when it has remote hosting. `SSH_DETECT_CLIENT` looks again only when it is asked with `refresh: true`.
//!
//! [`SshHostAdmin`] works on any thread, and the projects live on the app's own, so [`HostProjects`] stays there and
//! [`AppHostProjects`] is the way to it.
//!
//! [`SshHostAdmin`]: kangentic_remote_hosts::ssh::ssh_host_admin::SshHostAdmin

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use kangentic_config::config::AppPaths;
use kangentic_database::Stamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_git_worktrees::Worktrees;
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_ipc_task_handlers::projects::{ProjectMessages, ProjectRows};
use kangentic_ipc_task_lifecycle::projects::hide_project::HideProject;
use kangentic_ipc_task_lifecycle::projects::project_list_changed::notify_project_list_changed;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_remote_hosts::error::{HostError, Result};
use kangentic_remote_hosts::ssh::ssh_host_admin::{
    AdminProjects, RemoveFolder, RemoveProjectFolder,
};
use kangentic_remote_link::Later;
use kangentic_shared_domain::sessions::is_live_session_status;
use kangentic_shared_types::{Project, ProjectFolderLeft};
use tokio::sync::oneshot;

use crate::app::{Background, Failure, MainWindow, Sessions};
use crate::app_thread::AppThread;
use crate::task_parts::Work;

/// Removes what is left of a project's folder, once it is waited for. The answer is the folder that had to stay.
pub type FolderRemoval = Work<'static, Option<ProjectFolderLeft>>;

/// Lists the tasks of a project's board.
pub type ListTaskIds = Box<dyn FnOnce() -> std::result::Result<Vec<String>, Failure>>;

/// What the app does with the projects of a host: `projects.ts` and `hide-project.ts`.
pub trait HostedProjects {
    /// `listOnHost`
    ///
    /// # Errors
    /// When the projects cannot be read.
    fn on_host(&self, host_id: &str) -> std::result::Result<Vec<Project>, Failure>;

    /// `projectRepo.delete`
    ///
    /// # Errors
    /// When the projects cannot be written.
    fn delete(&self, project_id: &str) -> std::result::Result<(), Failure>;

    /// `cleanupProject`
    fn clean_up(&self, project: &Project) -> Work<'static, FolderRemoval>;

    /// `suspendProjectForHiding`
    fn suspend(&self, project: &Project, list_task_ids: ListTaskIds) -> Work<'static, ()>;

    /// `takeHiddenProjectOutOfApp`
    fn take_out_of_app(&self, project: &Project);

    /// `revealHostProjects`
    fn reveal(&self, host_id: &str) -> Work<'static, ()>;
}

/// The app's end, on the app's thread.
pub struct HostProjects {
    pub projects: Rc<dyn HostedProjects>,
    pub repos: ProjectRepos,
    pub sessions: Rc<dyn Sessions>,
    pub window: Rc<dyn MainWindow>,
    pub background: Rc<dyn Background>,
}

/// The [`AdminProjects`] of the app: `createSshHostAdmin`.
#[derive(Clone)]
pub struct AppHostProjects {
    pub app: AppThread<HostProjects>,
    pub paths: AppPaths,
    pub stamps: Arc<dyn Stamps + Send + Sync>,
    /// [`remove_home_mirrors`] makes the real one.
    pub remove_mirror: RemoveFolder,
}

/// `remoteProjectsRoot`: the folder that holds the folder of each project on a host.
#[must_use]
pub fn remote_projects_root(paths: &AppPaths) -> String {
    let folder = paths.remote_project_shell("x");
    text(folder.parent().map(Path::to_owned).unwrap_or_default())
}

/// `fs.rm(folder, { recursive: true, force: true, maxRetries: 3, retryDelay: 200 })`
#[must_use]
pub fn remove_home_mirrors(worktrees: Worktrees) -> RemoveFolder {
    Arc::new(move |folder| {
        let (worktrees, folder) = (worktrees.clone(), folder.to_owned());
        Box::pin(async move {
            let options = RemoveWithRetryOptions {
                delays: vec![Duration::ZERO],
                inner_max_retries: 3,
                inner_retry_delay: Duration::from_millis(200),
                budget: None,
            };
            let removed = worktrees.remove_with_retry(&folder, &options).await;
            removed.map_err(|error| HostError::new(error.to_string()))
        })
    })
}

fn text(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

/// The error of a host, which a report tells from a refusal by its kind.
fn host_error(error: Failure) -> HostError {
    match error.downcast::<HostError>() {
        Ok(error) => *error,
        Err(error) if error.is::<RefusalError>() => HostError::refusal(error.to_string()),
        Err(error) if error.is::<UserConfigurationError>() => {
            HostError::user_configuration(error.to_string())
        }
        Err(error) => HostError::new(error.to_string()),
    }
}

/// The original's app is there for as long as anything asks it.
fn app_is_gone() -> HostError {
    HostError::refusal("The app is closing.")
}

impl HostProjects {
    /// `boardTasksOf`. A project without a database has no tasks, and gets none by being asked.
    fn board_task_ids(
        repos: &ProjectRepos,
        project_id: &str,
    ) -> std::result::Result<Vec<String>, Failure> {
        let Some(database) = repos.databases.existing(project_id)? else {
            return Ok(Vec::new());
        };
        let tasks = TaskRepository::new(&database, &*repos.stamps).list(None)?;
        Ok(tasks.into_iter().map(|task| task.id).collect())
    }

    fn suspend(&self, project: &Project) -> Work<'static, ()> {
        let (repos, project_id) = (self.repos.clone(), project.id.clone());
        let list = Box::new(move || Self::board_task_ids(&repos, &project_id));
        self.projects.suspend(project, list)
    }

    fn remove(&self, project: &Project) -> Work<'static, RemoveProjectFolder> {
        let cleaning = self.projects.clean_up(project);
        let (projects, background) = (self.projects.clone(), self.background.clone());
        let project_id = project.id.clone();
        Box::pin(async move {
            let removal = cleaning.await?;
            projects.delete(&project_id)?;
            Ok(from_any_thread(&*background, removal))
        })
    }

    fn has_live_sessions(&self, host_id: &str) -> std::result::Result<bool, Failure> {
        let projects = self.projects.on_host(host_id)?;
        let ids: HashSet<&str> = projects.iter().map(|project| project.id.as_str()).collect();
        let sessions = self.sessions.list();
        Ok(sessions.iter().any(|session| {
            ids.contains(&*session.project_id) && is_live_session_status(session.status)
        }))
    }

    fn reveal(&self, host_id: &str) -> Work<'static, ()> {
        notify_project_list_changed(&*self.window);
        self.projects.reveal(host_id)
    }
}

/// The removal starts once it is asked for, on the app's thread. It is dropped when nobody ever does.
fn from_any_thread(background: &dyn Background, removal: FolderRemoval) -> RemoveProjectFolder {
    let (start, started) = oneshot::channel::<()>();
    let (tell, told) = oneshot::channel();
    background.spawn(Box::pin(async move {
        if started.await.is_ok() {
            // Whoever asked may be gone.
            let _ = tell.send(removal.await.map_err(host_error));
        }
    }));
    Box::new(move || {
        // When the app is gone, `told` says so.
        let _ = start.send(());
        Box::pin(async move { told.await.unwrap_or_else(|_| Err(app_is_gone())) })
    })
}

impl AppHostProjects {
    fn ask<Answer: Send + 'static>(
        &self,
        read: impl FnOnce(&HostProjects) -> std::result::Result<Answer, Failure> + Send + 'static,
    ) -> Result<Answer> {
        let answer = self.app.ask(move |app| read(app).map_err(host_error));
        answer.unwrap_or_else(|| Err(app_is_gone()))
    }

    /// Work that begins with this call, and goes on when nobody waits for it.
    fn begin<Answer: Send + 'static>(
        &self,
        work: impl FnOnce(&HostProjects) -> Work<'static, Answer> + Send + 'static,
    ) -> Later<Result<Answer>> {
        let (tell, told) = oneshot::channel();
        self.app.tell(move |app| {
            let work = work(app);
            app.background.spawn(Box::pin(async move {
                let _ = tell.send(work.await.map_err(host_error));
            }));
        });
        Box::pin(async move { told.await.unwrap_or_else(|_| Err(app_is_gone())) })
    }
}

impl AdminProjects for AppHostProjects {
    fn list_on_host(&self, host_id: &str) -> Result<Vec<Project>> {
        let host_id = host_id.to_owned();
        self.ask(move |app| app.projects.on_host(&host_id))
    }

    fn remove_project(&self, project: &Project) -> Later<Result<RemoveProjectFolder>> {
        let project = project.clone();
        self.begin(move |app| app.remove(&project))
    }

    fn suspend_project_sessions(&self, project: &Project) -> Later<Result<()>> {
        let project = project.clone();
        self.begin(move |app| app.suspend(&project))
    }

    fn hide_project(&self, project: &Project) -> Result<()> {
        let project = project.clone();
        self.ask(move |app| {
            app.projects.take_out_of_app(&project);
            Ok(())
        })
    }

    fn has_live_sessions(&self, host_id: &str) -> Result<bool> {
        let host_id = host_id.to_owned();
        self.ask(move |app| app.has_live_sessions(&host_id))
    }

    fn reveal_projects(&self, host_id: &str) -> Later<Result<()>> {
        let host_id = host_id.to_owned();
        self.begin(move |app| app.reveal(&host_id))
    }

    fn projects_changed(&self) {
        self.app
            .tell(|app| notify_project_list_changed(&*app.window));
    }

    fn new_shell_folder(&self) -> String {
        text(self.paths.remote_project_shell(&self.stamps.new_id()))
    }

    fn remove_home_mirror(&self, host_id: &str) -> Later<Result<()>> {
        (self.remove_mirror)(&text(self.paths.remote_home_mirror(host_id)))
    }
}

/// The projects of the app.
#[derive(Clone)]
pub struct AppHostedProjects {
    pub messages: ProjectMessages,
    pub rows: Rc<dyn ProjectRows>,
    pub hiding: HideProject,
}

impl HostedProjects for AppHostedProjects {
    fn on_host(&self, host_id: &str) -> std::result::Result<Vec<Project>, Failure> {
        Ok(self.rows.on_host(host_id)?)
    }

    fn delete(&self, project_id: &str) -> std::result::Result<(), Failure> {
        Ok(self.rows.delete(project_id)?)
    }

    fn clean_up(&self, project: &Project) -> Work<'static, FolderRemoval> {
        let (messages, project) = (self.messages.clone(), project.clone());
        Box::pin(async move {
            let removal = messages.clean_up(&project.id, &project.path).await?;
            let removing: FolderRemoval = Box::pin(async move { Ok(removal.run(None).await) });
            Ok(removing)
        })
    }

    fn suspend(&self, project: &Project, list_task_ids: ListTaskIds) -> Work<'static, ()> {
        let (hiding, project) = (self.hiding.clone(), project.clone());
        Box::pin(async move { hiding.suspend(&project, list_task_ids).await })
    }

    fn take_out_of_app(&self, project: &Project) {
        self.hiding.take_out_of_app(project);
    }

    fn reveal(&self, host_id: &str) -> Work<'static, ()> {
        let (messages, host_id) = (self.messages.clone(), host_id.to_owned());
        Box::pin(async move { messages.reveal_on_host(&host_id).await })
    }
}

impl fmt::Debug for HostProjects {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HostProjects")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppHostProjects {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppHostProjects")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppHostedProjects {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppHostedProjects")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use futures_util::FutureExt as _;
    use futures_util::future::LocalBoxFuture;
    use kangentic_error_reporting::refusal::RefusalError;
    use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
    use kangentic_remote_hosts::error::{ErrorKind, HostError};

    use super::{FolderRemoval, from_any_thread, host_error};
    use crate::app::Background;

    /// Holds what it is given to do, for the test to run.
    #[derive(Default)]
    struct Later(RefCell<Vec<LocalBoxFuture<'static, ()>>>);

    impl Background for Later {
        fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
            self.0.borrow_mut().push(work);
        }
    }

    fn removal(removed: &Rc<Cell<bool>>) -> FolderRemoval {
        let removed = Rc::clone(removed);
        Box::pin(async move {
            removed.set(true);
            Ok(None)
        })
    }

    #[test]
    fn a_project_folder_that_nobody_asks_to_remove_stays() {
        let (background, removed) = (Later::default(), Rc::default());
        let ask = from_any_thread(&background, removal(&removed));
        let mut work = background.0.borrow_mut().pop().unwrap();
        assert!((&mut work).now_or_never().is_none(), "it did not wait");
        drop(ask);
        assert!(work.now_or_never().is_some());
        assert!(!removed.get());
    }

    #[test]
    fn a_removal_that_the_app_cannot_run_any_more_is_refused() {
        let (background, removed) = (Later::default(), Rc::default());
        let ask = from_any_thread(&background, removal(&removed));
        background.0.borrow_mut().clear();
        let error = ask().now_or_never().unwrap().err().unwrap();
        assert!(error.to_string().contains("The app is closing."), "{error}");
        assert!(!removed.get());
    }

    /// A report leaves a refusal out, so it has to stay one.
    #[test]
    fn an_error_keeps_its_kind_on_its_way_to_the_hosts() {
        let refused = host_error(RefusalError::new("No").into());
        assert_eq!(refused.kind, ErrorKind::Refusal);
        let own = host_error(UserConfigurationError::new("Set it up").into());
        assert_eq!(own.kind, ErrorKind::UserConfiguration);
        let own_already = host_error(HostError::refusal("Not now").into());
        assert_eq!(own_already.kind, ErrorKind::Refusal);
        assert_eq!(own_already.to_string(), "Not now");
        let broken = host_error("It broke".into());
        assert_eq!(broken.kind, ErrorKind::default());
    }
}
