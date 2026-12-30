//! The dialog of a global database that cannot be read, at the start and while the app runs. The window's program shows
//! it for the core.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use kangentic_artifact_viewer::bridge::messages::projects::OnPathMissing;
use kangentic_config::databases::{
    Databases, DialogWindows, GlobalDatabaseDialog, MessageBox, SoftDatabase,
};
use kangentic_ipc_helpers::app::Failure;
use kangentic_ipc_task_handlers::projects::ProjectMessages;
use kangentic_shared_types::ipc;
use kangentic_startup::quit::clean_up::StepError;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::database_reports::DatabaseReports;
use crate::desk::Desk;
use crate::pushes::Pushes;
use crate::shared::AppProjects;
use crate::startup::app_program::is_played;
use crate::window::window_link::{WindowError, WindowLink};
use crate::window_messages::{ShownMessage, WindowAct, WindowCall};

/// How long the core waits for the window to close before it ends without it.
const CLOSES_WITHIN: Duration = Duration::from_secs(5);
/// How long the start waits for a window that can show its dialog, and how often it looks. A window can open after it.
const WINDOW_OPENS_WITHIN: Duration = Duration::from_secs(60);
const LOOKS_AGAIN: Duration = Duration::from_millis(100);
/// How long a page that loads again may take until it hears of a folder that is gone.
const PAGE_LOADS_WITHIN: Duration = Duration::from_secs(30);

/// The main window, which is the only one that the dialog is shown over.
#[derive(Clone)]
struct OverTheMainWindow {
    link: WindowLink,
    pushes: Pushes,
    runtime: Handle,
    /// Asks the core to end.
    stop: Arc<Notify>,
}

impl OverTheMainWindow {
    /// The window goes before the core. One that is still there would start the next core.
    fn closes(&self) -> impl Future<Output = ()> + Send + use<> {
        let (page, act) = (None, WindowAct::Destroy);
        let closed = self.link.ask::<Value>(WindowCall::OnWindow { page, act });
        async move {
            // It is gone in every case but the last: it answered, it went without an answer, or it does not answer.
            let _ = tokio::time::timeout(CLOSES_WITHIN, closed).await;
        }
    }
}

impl DialogWindows for OverTheMainWindow {
    type Window = ();

    fn all(&self) -> Vec<()> {
        vec![()]
    }

    /// Without one, showing the message fails and says so.
    fn is_destroyed(&self, _main: &()) -> bool {
        false
    }

    fn is_visible(&self, _main: &()) -> bool {
        true
    }

    /// Only the start asks without a parent.
    async fn show_message_box(
        &self,
        parent: Option<&()>,
        message: MessageBox,
    ) -> Result<usize, Box<dyn Error + Send + Sync>> {
        let shown = WindowCall::ShowMessage(ShownMessage {
            page: None,
            is_error: true,
            title: message.title.to_owned(),
            message: message.message,
            detail: message.detail,
            buttons: message.buttons,
            plain_buttons: true,
            default_button: Some(message.default_button),
            cancel_button: Some(message.cancel_button),
        });
        let until = Instant::now() + WINDOW_OPENS_WITHIN;
        loop {
            match self.link.ask::<usize>(shown.clone()).await {
                Err(WindowError::NoWindow) if parent.is_none() && Instant::now() < until => {
                    tokio::time::sleep(LOOKS_AGAIN).await;
                }
                answer => return Ok(answer?),
            }
        }
    }

    fn send_project_list_changed(&self, _main: &()) {
        self.pushes.send_on(ipc::PROJECT_LIST_CHANGED, &[]);
    }

    fn quit(&self) {
        let (closes, stop) = (self.closes(), Arc::clone(&self.stop));
        self.runtime.spawn(async move {
            closes.await;
            stop.notify_one();
        });
    }
}

/// One dialog for the start and for what fails later, so that never two of them ask.
pub struct DatabaseDialog {
    dialog: Arc<GlobalDatabaseDialog<OverTheMainWindow>>,
    soft: Arc<SoftDatabase>,
    reports: Arc<DatabaseReports>,
    main: OverTheMainWindow,
    databases: Arc<Databases>,
    /// The folder that the start names, for as long as the database cannot be read.
    named: Rc<RefCell<Option<String>>>,
}

impl DatabaseDialog {
    pub fn new(desk: &Desk, stop: &Arc<Notify>) -> Self {
        let main = OverTheMainWindow {
            link: desk.window.clone(),
            pushes: desk.pushes.clone(),
            runtime: desk.runtime.clone(),
            stop: Arc::clone(stop),
        };
        let (databases, soft) = (Arc::clone(&desk.databases), Arc::clone(&desk.soft));
        let dialog = GlobalDatabaseDialog::new(
            Arc::clone(&databases),
            Arc::clone(&soft),
            main.clone(),
            is_played(),
        );
        Self {
            dialog,
            soft,
            reports: Arc::clone(&desk.database_reports),
            main,
            databases,
            named: Rc::default(),
        }
    }

    /// Opens the folder that the start names. While the database cannot be read, [`Self::ensure_readable`] does it later.
    pub fn open_named(
        &self,
        path: String,
        messages: ProjectMessages,
    ) -> impl Future<Output = Result<(), Failure>> + use<> {
        let (databases, named) = (Arc::clone(&self.databases), Rc::clone(&self.named));
        async move {
            let opened = messages.open_by_path(&path, None).await;
            if opened.is_err() && databases.global().is_err() {
                named.replace(Some(path));
            }
            opened.map(drop)
        }
    }

    /// `setGlobalDbFailureNotifier`
    pub fn tell_of_failures(&self) {
        let (dialog, runtime) = (Arc::clone(&self.dialog), self.main.runtime.clone());
        let reports = Arc::clone(&self.reports);
        self.soft
            .set_failure_notifier(Arc::new(move |error, operation| {
                tracing::error!("[db] {operation}: {error}");
                reports.global_unread(error, operation);
                if let Some(asking) = dialog.notify_unavailable(error, operation, Some(())) {
                    runtime.spawn(asking);
                }
            }));
    }

    /// `ensureGlobalDbReadable`. The page is there already and has read nothing. So it loads again once the database opens,
    /// with the project that the start could not find.
    pub fn ensure_readable(
        &self,
        projects: AppProjects,
        messages: ProjectMessages,
    ) -> impl Future<Output = Result<(), StepError>> + use<> {
        let (dialog, main) = (Arc::clone(&self.dialog), self.main.clone());
        let named = Rc::clone(&self.named);
        async move {
            if let Err(error) = dialog.ensure_readable().await {
                main.closes().await;
                return Err(error as StepError);
            }
            if !main.pushes.take_unread() {
                return Ok(());
            }
            let named = named.take();
            let mut is_open = false;
            if let Some(path) = named {
                match messages.open_by_path(&path, None).await {
                    Ok(_) => is_open = true,
                    Err(why) => tracing::error!("[start] the folder was not opened: {why}"),
                }
            }
            if !is_open {
                open_last(&main.pushes, &projects, &messages);
            }
            let (page, act) = (None, WindowAct::Reload);
            // Without a window there is no page that has missed anything.
            let _ = main
                .link
                .ask::<Value>(WindowCall::OnWindow { page, act })
                .await;
            Ok(())
        }
    }
}

/// Opens the project that was open last. The page that loads next says why there is none, or asks where its folder is.
fn open_last(pushes: &Pushes, projects: &AppProjects, messages: &ProjectMessages) {
    let last = match projects.rows(|projects| projects.get_last_opened()) {
        Ok(Some(last)) => last,
        Ok(None) => return,
        Err(why) => return pushes.no_project(why.to_string()),
    };
    let Err(why) = messages.open_at_start(&last.id) else {
        return;
    };
    let why = why.to_string();
    tracing::error!("[start] the project did not open: {why}");
    if !why.contains(ipc::PROJECT_PATH_MISSING_PREFIX) {
        return pushes.no_project(why);
    }
    let (mut boards, pushes) = (pushes.boards(), pushes.clone());
    tokio::task::spawn_local(async move {
        if let Ok(Ok(())) = tokio::time::timeout(PAGE_LOADS_WITHIN, boards.changed()).await {
            pushes.send(&OnPathMissing { project: last });
        }
    });
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_config::databases::SoftlyOptions;
    use kangentic_core_link::{Follower, Role, Services, Update, Window, claim};
    use kangentic_run_guard::RunGuard;
    use tokio::task::LocalSet;

    use super::*;
    use crate::window_messages::{Standing, WindowAnswer, WindowAsks, WindowStands};

    /// A window that hears what the core asks through this link.
    async fn window_of(guard: &RunGuard, link: &WindowLink) -> (Window, Follower<WindowAsks>) {
        let mut services = Services::new();
        link.register(&mut services).unwrap();
        let claim = claim(guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));
        let window = Window::connect(guard, Role::Core).await.unwrap();
        let mut asks = window.follow::<WindowAsks>().await.unwrap();
        assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));
        let (page, now) = (None, Standing::default());
        window.request(&WindowStands { page, now }).await.unwrap();
        (window, asks)
    }

    #[tokio::test]
    async fn a_failed_read_is_asked_about_once_until_a_retry_opens_the_database() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let playing = async {
            let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
            let desk = Desk::new(&guard, Handle::current(), timers).unwrap();
            let (window, mut asks) = window_of(&guard, &desk.window).await;
            DatabaseDialog::new(&desk, &Arc::default()).tell_of_failures();
            let fail = |why: &'static str| {
                let options = SoftlyOptions {
                    notify: true,
                    ..SoftlyOptions::default()
                };
                let read = || Err::<(), _>(std::io::Error::other(why));
                desk.soft.softly("projects.list", (), read, options);
            };
            fail("the first");
            fail("the second");
            for (asked, why) in [(1, "the first"), (2, "the third")] {
                let (id, message) = loop {
                    let Update::Change { change, .. } = asks.next().await.unwrap() else {
                        panic!("the line starts over");
                    };
                    // The core also gets in touch with the Browser panes.
                    if let WindowCall::ShowMessage(message) = change.call {
                        break (change.id, message);
                    }
                };
                assert_eq!(message.message, "Kangentic can't read its database");
                assert!(message.detail.contains(why), "{}", message.detail);
                // The first button, which tries again.
                let answer = Ok(Value::from(0));
                window.request(&WindowAnswer { id, answer }).await.unwrap();
                // Then the pages load their list of projects.
                while desk.pushes.count() < asked {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                if asked == 1 {
                    fail("the third");
                }
            }
            desk.close();
        };
        let limit = Duration::from_secs(30);
        let thread = LocalSet::new();
        let played = thread.run_until(tokio::time::timeout(limit, playing));
        played.await.unwrap();
    }

    /// What the dialog says and when it comes is recorded in `config`. This is the way to the window and back.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_window_asks_and_goes_before_the_core_ends() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, _news) = WindowLink::new(Arc::new(kangentic_browser_pane::UnavailablePanes));
        let (window, mut asks) = window_of(&guard, &link).await;

        let stop = Arc::new(Notify::new());
        let main = OverTheMainWindow {
            link,
            pushes: Pushes::default(),
            runtime: Handle::current(),
            stop: Arc::clone(&stop),
        };
        let person = tokio::spawn(async move {
            let mut shown = Vec::new();
            loop {
                let Update::Change { change, .. } = asks.next().await.unwrap() else {
                    panic!("the line starts over");
                };
                let is_last = matches!(
                    change.call,
                    WindowCall::OnWindow {
                        page: None,
                        act: WindowAct::Destroy
                    }
                );
                if let WindowCall::ShowMessage(message) = change.call {
                    shown.push(message);
                }
                // The second button of a message. Nobody reads it of the other calls.
                let (id, answer) = (change.id, Ok(Value::from(1)));
                window.request(&WindowAnswer { id, answer }).await.unwrap();
                if is_last {
                    return shown;
                }
            }
        });

        let buttons = vec!["Retry".to_owned(), "Quit".to_owned()];
        let message = MessageBox {
            title: "Kangentic",
            message: "It cannot be read".to_owned(),
            detail: "index.db".to_owned(),
            buttons: buttons.clone(),
            default_button: 0,
            cancel_button: 1,
        };
        assert_eq!(main.show_message_box(Some(&()), message).await.unwrap(), 1);
        main.quit();
        let shown = person.await.unwrap();
        tokio::time::timeout(CLOSES_WITHIN, stop.notified())
            .await
            .unwrap();
        let expected = ShownMessage {
            page: None,
            is_error: true,
            title: "Kangentic".to_owned(),
            message: "It cannot be read".to_owned(),
            detail: "index.db".to_owned(),
            buttons,
            plain_buttons: true,
            default_button: Some(0),
            cancel_button: Some(1),
        };
        assert_eq!(shown, [expected]);
    }
}
