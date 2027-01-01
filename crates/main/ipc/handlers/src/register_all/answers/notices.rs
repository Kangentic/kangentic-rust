//! What the notices of the system ask of the app (`DesktopNotifierOptions`).

use std::fmt;
use std::rc::Rc;

use kangentic_ipc_session_handlers::system::notifications::NotificationMessages;
use kangentic_ipc_task_lifecycle::projects::project_repos::ProjectRepos;
use kangentic_shared_domain::notifications::effective_notification_config;
use kangentic_shared_types::{NotificationConfig, NotificationInput, Task};
use kangentic_workflows::Workflows;
use kangentic_workflows::agent::agent_app::Settings;
use kangentic_workflows::app::Projects;

use crate::app::{Failure, HANDLER_STEP, OpenProject, Reports};
use crate::notifications::desktop_notifier::NoticeApp;
use crate::register_all::ipc_context::AppWindow;

/// Where a notice's words come from, and where it goes.
pub trait NoticeSources {
    /// # Errors
    /// When the project's database cannot be read, here and below.
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Failure>;

    /// The title of `workflowOfTask`. The workflow may be another project's.
    ///
    /// # Errors
    /// See [`NoticeSources::task`].
    fn workflow_title(&self, task: &Task, project_id: &str) -> Result<Option<String>, Failure>;

    /// `showDesktopNotification`
    ///
    /// # Errors
    /// When the system shows none.
    fn show(&self, input: NotificationInput) -> Result<(), Failure>;
}

/// The real [`NoticeSources`].
pub struct AppNotices {
    pub repos: ProjectRepos,
    pub workflows: Rc<Workflows>,
    pub notices: Rc<NotificationMessages>,
}

impl NoticeSources for AppNotices {
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Failure> {
        let repos = self.repos.of(Some(project_id))?;
        Ok(repos.tasks().get_by_id(task_id)?)
    }

    fn workflow_title(&self, task: &Task, project_id: &str) -> Result<Option<String>, Failure> {
        let workflow = self.workflows.workflow_of_task(task, project_id)?;
        Ok(workflow.map(|workflow| workflow.title))
    }

    fn show(&self, input: NotificationInput) -> Result<(), Failure> {
        self.notices.show(input);
        Ok(())
    }
}

impl fmt::Debug for AppNotices {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AppNotices").finish_non_exhaustive()
    }
}

/// The app, for its notices and its badge.
#[derive(Clone)]
pub struct NoticeAnswers {
    pub settings: Rc<dyn Settings>,
    pub open: Rc<dyn OpenProject>,
    pub window: Rc<dyn AppWindow>,
    pub projects: Rc<dyn Projects>,
    pub sources: Rc<dyn NoticeSources>,
    pub reports: Rc<dyn Reports>,
}

impl NoticeAnswers {
    /// A notice without the words that could not be read still goes out.
    fn or_report(
        &self,
        step: &'static str,
        title: Result<Option<String>, Failure>,
    ) -> Option<String> {
        title.unwrap_or_else(|error| {
            let tags = [("area", "system"), ("step", step)];
            self.reports.report(HANDLER_STEP, &*error, &tags, &[]);
            None
        })
    }
}

impl NoticeApp for NoticeAnswers {
    fn notification_config(&self) -> NotificationConfig {
        effective_notification_config(&self.settings.global().notifications)
    }

    fn active_project_id(&self) -> Option<String> {
        self.open.id()
    }

    fn is_window_focused(&self) -> bool {
        self.window.is_focused()
    }

    fn flash_frame(&self) {
        self.window.flash_frame();
    }

    fn task_title(&self, project_id: &str, task_id: &str) -> Option<String> {
        let task = self.sources.task(project_id, task_id);
        self.or_report(
            "notification_task_title",
            task.map(|task| Some(task?.title)),
        )
    }

    fn project_name(&self, project_id: &str) -> Result<Option<String>, Failure> {
        Ok(self.projects.get(project_id)?.map(|project| project.name))
    }

    fn workflow_title(&self, project_id: &str, task_id: &str) -> Option<String> {
        let title = self
            .sources
            .task(project_id, task_id)
            .and_then(|task| match task {
                Some(task) => self.sources.workflow_title(&task, project_id),
                None => Ok(None),
            });
        self.or_report("notification_workflow_title", title)
    }

    fn show_notification(&self, input: NotificationInput) -> Result<(), Failure> {
        self.sources.show(input)
    }
}

impl fmt::Debug for NoticeAnswers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NoticeAnswers")
            .finish_non_exhaustive()
    }
}
