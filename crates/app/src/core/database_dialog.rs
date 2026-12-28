//! The dialog of a global database that cannot be read while the app runs. The window's program shows it for the core.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use kangentic_config::databases::{DialogWindows, GlobalDatabaseDialog, MessageBox};
use kangentic_shared_types::ipc;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::Notify;

use super::app_program::is_test;
use super::desk::Desk;
use super::pushes::Pushes;
use super::window_link::WindowLink;
use crate::window_messages::{ShownMessage, WindowAct, WindowCall};

/// How long the core waits for the window to close before it ends without it.
const CLOSES_WITHIN: Duration = Duration::from_secs(5);

/// The main window, which is the only one that the dialog is shown over.
struct OverTheMainWindow {
    link: WindowLink,
    pushes: Pushes,
    runtime: Handle,
    /// Asks the core to end.
    stop: Arc<Notify>,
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

    async fn show_message_box(
        &self,
        _parent: Option<&()>,
        message: MessageBox,
    ) -> Result<usize, Box<dyn Error + Send + Sync>> {
        let shown = self
            .link
            .ask::<usize>(WindowCall::ShowMessage(ShownMessage {
                page: None,
                is_error: true,
                title: message.title.to_owned(),
                message: message.message,
                detail: message.detail,
                buttons: message.buttons,
                plain_buttons: true,
                default_button: Some(message.default_button),
                cancel_button: Some(message.cancel_button),
            }));
        Ok(shown.await?)
    }

    fn send_project_list_changed(&self, _main: &()) {
        self.pushes.send_on(ipc::PROJECT_LIST_CHANGED, &[]);
    }

    /// The window goes first. One that is still there would start the next core.
    fn quit(&self) {
        let (page, act) = (None, WindowAct::Destroy);
        let closed = self.link.ask::<Value>(WindowCall::OnWindow { page, act });
        let stop = Arc::clone(&self.stop);
        self.runtime.spawn(async move {
            // It is gone in every case but the last: it answered, it went without an answer, or it does not answer.
            let _ = tokio::time::timeout(CLOSES_WITHIN, closed).await;
            stop.notify_one();
        });
    }
}

/// `setGlobalDbFailureNotifier`
pub fn tell_of_failures(desk: &Desk, stop: &Arc<Notify>) -> impl Fn() + use<> {
    let windows = OverTheMainWindow {
        link: desk.window.clone(),
        pushes: desk.pushes.clone(),
        runtime: desk.runtime.clone(),
        stop: Arc::clone(stop),
    };
    let (databases, soft) = (Arc::clone(&desk.databases), Arc::clone(&desk.soft));
    let dialog = GlobalDatabaseDialog::new(databases, Arc::clone(&soft), windows, is_test());
    let runtime = desk.runtime.clone();
    move || {
        let (dialog, runtime) = (Arc::clone(&dialog), runtime.clone());
        soft.set_failure_notifier(Arc::new(move |error, operation| {
            tracing::error!("[db] {operation}: {error}");
            if let Some(asking) = dialog.notify_unavailable(error, operation, Some(())) {
                runtime.spawn(asking);
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use kangentic_core_link::{Role, Services, Update, Window, claim};
    use kangentic_run_guard::RunGuard;

    use super::*;
    use crate::window_messages::{Standing, WindowAnswer, WindowAsks, WindowStands};

    /// What the dialog says and when it comes is recorded in `config`. This is the way to the window and back.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_window_asks_and_goes_before_the_core_ends() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (link, _news) = WindowLink::new(Arc::new(kangentic_browser_pane::UnavailablePanes));
        let mut services = Services::new();
        link.register(&mut services).unwrap();
        let claim = claim(&guard, Role::Core).unwrap();
        tokio::spawn(claim.serve(services, std::future::pending()));
        let window = Window::connect(&guard, Role::Core).await.unwrap();
        let mut asks = window.follow::<WindowAsks>().await.unwrap();
        assert!(matches!(asks.next().await.unwrap(), Update::Whole { .. }));
        let (page, now) = (None, Standing::default());
        window.request(&WindowStands { page, now }).await.unwrap();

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
