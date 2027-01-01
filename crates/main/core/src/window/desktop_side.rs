//! What needs the desktop: the dialogs, the clipboard, the notices of the system, the number on the app's icon, and
//! what a page asks of its own window. The notices and the number come with the agents.

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_automations::app::AutomationNotices;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::TaskRepository;
use kangentic_ipc_handlers::notifications::app_badge::{
    AppBadge, AppBadgeParts, OfSession, OfTask,
};
use kangentic_ipc_handlers::notifications::app_badge_display::{TaskbarBadge, system_badge};
use kangentic_ipc_handlers::notifications::badge_overlay_image::OverlayImages;
use kangentic_ipc_handlers::notifications::design_agent_hold::DesignAgentHold;
use kangentic_ipc_handlers::notifications::desktop_notifier::{
    DesktopNotifier, DesktopNotifierParts, NoticeApp,
};
use kangentic_ipc_session_handlers::system::clipboard::ClipboardMessages;
use kangentic_ipc_session_handlers::system::dialogs::DialogMessages;
use kangentic_ipc_session_handlers::system::notifications::{AppEventSounds, NotificationMessages};
use kangentic_ipc_session_handlers::system::settings::AppBadge as RefreshedBadge;
use kangentic_ipc_session_handlers::system::windows::{AppWindow, WindowMessages};
use kangentic_ipc_task_lifecycle::app::{Failure, OpenProject as _};
use kangentic_ipc_task_lifecycle::files::clipboard_image::PastedImages;
use kangentic_notifications::custom_sound::CustomSounds;
use kangentic_shared_domain::notifications::effective_notification_config;
use kangentic_shared_types::{NotificationConfig, NotificationInput, Task};
use kangentic_workflows::Workflows;
use kangentic_workflows::agent::agent_app::Settings as _;
use kangentic_workflows::app::Databases;
use kangentic_workflows::turn::turn_app::TaskNotice;

use crate::agent::agents::home_folder;
use crate::desk::Desk;
use crate::pty::live::LiveAgents;
use crate::remote::phones::PhonesLater;
use crate::shared::{AppProjects, AppSettings, OnTheDesk, Shared};
use kangentic_window::desktop::Desktop;
use kangentic_window_link::WindowCall;

/// The badge, for the settings that are made before it.
#[derive(Clone, Default)]
pub struct BadgeLater(Rc<OnceCell<Rc<AppBadge>>>);

impl RefreshedBadge for BadgeLater {
    fn refresh(&self) {
        if let Some(badge) = self.0.get() {
            badge.refresh();
        }
    }
}

/// The notices of the workflows, which are made before the notifier.
#[derive(Clone, Default)]
pub struct NotifierLater(Rc<OnceCell<Rc<DesktopNotifier>>>);

impl NotifierLater {
    pub fn notify(&self, notice: &TaskNotice) -> Result<(), Failure> {
        self.0
            .get()
            .map_or(Ok(()), |notifier| notifier.notify_workflow_task(notice))
    }
}

/// The notices of the automations, which are made before the messages that show them.
#[derive(Clone)]
pub struct NoticesLater {
    desktop: Rc<OnceCell<Rc<NotificationMessages>>>,
    phones: PhonesLater,
}

impl NoticesLater {
    pub fn new(phones: PhonesLater) -> Self {
        Self {
            desktop: Rc::default(),
            phones,
        }
    }
}

impl AutomationNotices for NoticesLater {
    fn show_desktop(&self, input: &NotificationInput) -> Result<(), Failure> {
        if let Some(messages) = self.desktop.get() {
            messages.show(input.clone());
        }
        Ok(())
    }

    fn notify_phones(&self, input: &NotificationInput) -> Result<(), Failure> {
        self.phones.automation(input);
        Ok(())
    }
}

/// See the module.
pub struct DesktopSide {
    pub dialogs: Rc<DialogMessages>,
    pub clipboard: Rc<ClipboardMessages>,
    pub notifications: Rc<NotificationMessages>,
    pub windows: Rc<WindowMessages>,
    /// Only with agents, so only where `may_start.rs` lets them start.
    news: Option<(Rc<DesktopNotifier>, Rc<AppBadge>)>,
}

impl DesktopSide {
    pub fn new(
        desk: &Desk,
        shared: &Shared,
        live: Option<&LiveAgents>,
        workflows: &Rc<Workflows>,
    ) -> Self {
        let platform = Platform::current();
        let desktop = Rc::new(shared.desktop.clone());
        let config_dir = desk.databases.paths().config_dir().to_owned();
        let window: Rc<dyn AppWindow> = Rc::new(shared.desktop.main_window());
        let notifications = Rc::new(NotificationMessages {
            settings: Rc::new(shared.settings.clone()),
            window: Rc::clone(&window),
            notices: desktop.clone(),
            sounds: Rc::new(AppEventSounds {
                sounds: CustomSounds {
                    files: Arc::new(SystemFiles),
                    platform,
                    config_directory: config_dir.display().to_string(),
                },
                dialogs: desktop.clone(),
            }),
        });
        // Nobody else sets it.
        let _ = shared.notices.desktop.set(Rc::clone(&notifications));
        let news = live.map(|live| {
            let app = AppOfNotices {
                projects: shared.projects.clone(),
                settings: shared.settings.clone(),
                window,
                workflows: Rc::clone(workflows),
                notifications: Rc::clone(&notifications),
            };
            let (notifier, badge) = notices(desk, &shared.desktop, live, Rc::new(app), workflows);
            // Nobody else sets them.
            let _ = shared.notifier.0.set(Rc::clone(&notifier));
            let _ = shared.badge.0.set(Rc::clone(&badge));
            (notifier, badge)
        });
        let temp = std::env::temp_dir().to_string_lossy().into_owned();
        Self {
            dialogs: Rc::new(DialogMessages {
                dialogs: desktop.clone(),
                files: Arc::new(SystemFiles),
                platform,
                // The user looks for a folder of their own.
                home: std::env::home_dir().map_or_else(
                    || home_folder(&config_dir),
                    |home| home.to_string_lossy().into_owned(),
                ),
                last_parent: Rc::default(),
            }),
            clipboard: Rc::new(ClipboardMessages {
                clipboard: desktop.clone(),
                text: desktop.clone(),
                pasted: Rc::new(PastedImages::new(Arc::new(SystemFiles), platform, &temp)),
                timers: Rc::clone(&desk.timers),
            }),
            notifications,
            windows: Rc::new(WindowMessages { pages: desktop }),
            news,
        }
    }

    pub fn start_notices(&self) {
        if let Some((notifier, _)) = &self.news {
            notifier.start();
        }
    }

    pub fn start_badge(&self) {
        if let Some((_, badge)) = &self.news {
            badge.start();
        }
    }

    pub fn ending(&self) -> impl FnOnce() + use<> {
        let news = self.news.clone();
        move || {
            if let Some((notifier, badge)) = news {
                notifier.dispose();
                badge.dispose();
            }
        }
    }
}

fn notices(
    desk: &Desk,
    desktop: &Desktop,
    live: &LiveAgents,
    app: Rc<AppOfNotices>,
    workflows: &Rc<Workflows>,
) -> (Rc<DesktopNotifier>, Rc<AppBadge>) {
    let of_workflow = Rc::clone(workflows);
    let is_workflow_step_task: OfTask =
        Rc::new(move |project_id, task_id| of_workflow.is_running_step_task(project_id, task_id));
    let own_calls = live.sessions.own_calls.clone();
    let is_in_own_call: OfSession = Rc::new(move |session_id| own_calls.is_in_own_call(session_id));
    let notifier = DesktopNotifier::new(DesktopNotifierParts {
        sessions: live.app.clone(),
        app: app.clone(),
        timers: Rc::clone(&desk.timers),
        is_workflow_step_task: is_workflow_step_task.clone(),
        is_in_own_call: is_in_own_call.clone(),
        design_agent_hold: DesignAgentHold::new(live.app.clone(), Rc::new(OnTheDesk)),
    });
    let badge = AppBadge::new(AppBadgeParts {
        sessions: live.app.clone(),
        background: Rc::new(OnTheDesk),
        notification_config: Rc::new(move || app.notification_config()),
        is_in_own_call,
        is_workflow_step_task,
        show: badge_display(desktop),
    });
    (notifier, badge)
}

/// `createAppBadgeDisplay`
pub fn badge_display(desktop: &Desktop) -> Rc<dyn Fn(usize)> {
    if Platform::current().is_windows() {
        let desktop = desktop.clone();
        let badge = TaskbarBadge::new(
            Rc::new(move || Rc::new(desktop.main_window())),
            Rc::new(OnTheDesk),
            OverlayImages::default(),
        );
        return Rc::new(move |count| badge.show(count));
    }
    let link = desktop.link.clone();
    system_badge(move |count| {
        link.tell(WindowCall::SetBadge(
            u32::try_from(count).unwrap_or(u32::MAX),
        ));
        true
    })
}

/// What the notices say of the app.
struct AppOfNotices {
    projects: AppProjects,
    settings: AppSettings,
    window: Rc<dyn AppWindow>,
    workflows: Rc<Workflows>,
    notifications: Rc<NotificationMessages>,
}

impl AppOfNotices {
    fn task(&self, project_id: &str, task_id: &str) -> Result<Option<Task>, Failure> {
        let database = Databases::get(&self.projects, project_id)?;
        Ok(TaskRepository::new(&database, &SystemStamps).get_by_id(task_id)?)
    }
}

impl NoticeApp for AppOfNotices {
    fn notification_config(&self) -> NotificationConfig {
        effective_notification_config(&self.settings.global().notifications)
    }

    fn active_project_id(&self) -> Option<String> {
        self.projects.open.id()
    }

    fn is_window_focused(&self) -> bool {
        self.window.is_focused()
    }

    fn flash_frame(&self) {
        self.window.flash(true);
    }

    fn task_title(&self, project_id: &str, task_id: &str) -> Option<String> {
        let task = self.task(project_id, task_id);
        task.unwrap_or_else(|error| {
            tracing::error!(error = %error, "[system] notification_task_title");
            None
        })
        .map(|task| task.title)
    }

    fn project_name(&self, project_id: &str) -> Result<Option<String>, Failure> {
        let project = self
            .projects
            .rows(|projects| projects.get_by_id(project_id))?;
        Ok(project.map(|project| project.name))
    }

    fn workflow_title(&self, project_id: &str, task_id: &str) -> Option<String> {
        let title = || {
            let Some(task) = self.task(project_id, task_id)? else {
                return Ok(None);
            };
            let workflow = self.workflows.workflow_of_task(&task, project_id)?;
            Ok::<_, Failure>(workflow.map(|workflow| workflow.title))
        };
        title().unwrap_or_else(|error| {
            tracing::error!(error = %error, "[system] notification_workflow_title");
            None
        })
    }

    fn show_notification(&self, input: NotificationInput) -> Result<(), Failure> {
        self.notifications.show(input);
        Ok(())
    }
}
