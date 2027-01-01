//! The notices the system shows for the app, and their sounds.

use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_notifications::custom_sound::CustomSounds;
use kangentic_shared_domain::notifications::{
    COMMAND_TERMINAL_NOTIFICATION_TASK_ID, desktop_sound_plan, effective_notification_config,
    resolve_event_sound,
};
use kangentic_shared_types::{
    CustomSoundPick, NotificationEventKey, NotificationInput, OrUnknown, ipc,
};
use kangentic_workflows::agent::agent_app::Settings;
use serde_json::json;

use super::dialogs::{Choice, FileFilter, OpenDialog, OpenDialogs};
use super::windows::AppWindow;
use crate::app::Failure;

/// `new Notification(options)`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopNotice {
    pub title: String,
    pub body: String,
    /// `None` leaves the sound to the system.
    pub silent: Option<bool>,
    /// A newer notice of the same id takes the place of the older one. `None` never does.
    pub id: Option<String>,
    /// The notices of a group are shown together.
    pub group_id: String,
}

/// What happens to a notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeEvent {
    /// The system did not show it.
    Failed(String),
    Clicked,
}

/// `Notification` of the system.
pub trait DesktopNotices {
    /// `isSupported`
    fn is_supported(&self) -> bool;

    /// `show`. The notice has to live until it was clicked, was closed or failed: `activeNotifications` of the
    /// original, without which a click on it is lost.
    fn show(&self, notice: DesktopNotice, heard: Rc<dyn Fn(NoticeEvent)>);
}

/// The sounds that the user chose a file for.
pub trait EventSounds {
    /// `pickCustomSound`
    fn pick(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> LocalBoxFuture<'static, Result<CustomSoundPick, Failure>>;

    /// `readCustomSound`
    fn read(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<u8>>, Failure>>;
}

/// The running app's own.
#[derive(Clone)]
pub struct AppEventSounds {
    pub sounds: CustomSounds,
    pub dialogs: Rc<dyn OpenDialogs>,
}

impl EventSounds for AppEventSounds {
    fn pick(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> LocalBoxFuture<'static, Result<CustomSoundPick, Failure>> {
        let Self { sounds, dialogs } = self.clone();
        Box::pin(async move {
            let mut failure = None;
            let ask = async |dialog: kangentic_notifications::custom_sound::SoundDialog| {
                let chosen = dialogs.show(OpenDialog {
                    choice: Choice::File,
                    title: None,
                    button_label: None,
                    message: None,
                    default_path: None,
                    filter: Some(FileFilter {
                        name: dialog.filter_name,
                        extensions: dialog.extensions.map(str::to_owned).into(),
                    }),
                });
                match chosen.await {
                    Ok(paths) => paths.into_iter().next(),
                    Err(error) => {
                        failure = Some(error);
                        None
                    }
                }
            };
            let picked = sounds.pick(&event, ask).await?;
            failure.map_or(Ok(picked), Err)
        })
    }

    fn read(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<u8>>, Failure>> {
        let sounds = self.sounds.clone();
        Box::pin(
            async move { Ok(tokio::task::spawn_blocking(move || sounds.read(&event)).await??) },
        )
    }
}

impl fmt::Debug for AppEventSounds {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppEventSounds")
            .finish_non_exhaustive()
    }
}

/// The messages about notices.
#[derive(Clone)]
pub struct NotificationMessages {
    pub settings: Rc<dyn Settings>,
    pub window: Rc<dyn AppWindow>,
    pub notices: Rc<dyn DesktopNotices>,
    pub sounds: Rc<dyn EventSounds>,
}

/// `notificationIdentity`, the `id`: a task's newer notice replaces its older one. Command Terminals share one task
/// id, so theirs replace nothing.
fn notice_id(input: &NotificationInput) -> Option<String> {
    (input.task_id != COMMAND_TERMINAL_NOTIFICATION_TASK_ID).then(|| input.task_id.clone())
}

/// Raises the window, and has its page go to what the notice was about once it has the focus.
fn open_from_notice(window: &Rc<dyn AppWindow>, input: &NotificationInput) {
    if window.is_destroyed() {
        return;
    }
    if window.is_minimized() {
        window.restore();
    }
    window.show();
    window.focus();
    let place = [json!(input.project_id), json!(input.task_id)];
    if window.is_focused() {
        window.send(ipc::NOTIFICATION_CLICKED, &place);
    } else {
        let page = window.clone();
        window.once_focused(Box::new(move || {
            page.send(ipc::NOTIFICATION_CLICKED, &place)
        }));
    }
}

impl NotificationMessages {
    /// `IPC.NOTIFICATION_SHOW`: `showDesktopNotification`.
    pub fn show(&self, input: NotificationInput) {
        let settings = effective_notification_config(&self.settings.global().notifications);
        if settings.muted {
            return;
        }
        if !self.notices.is_supported() {
            tracing::warn!("[NOTIFICATION] Notifications not supported on this system");
            return;
        }
        let event = input.event.as_ref().and_then(OrUnknown::known);
        let sound = event.and_then(|event| resolve_event_sound(&settings, event));
        let plan = desktop_sound_plan(sound.as_ref(), !self.window.is_destroyed());
        let notice = DesktopNotice {
            title: input.title.clone(),
            body: input.body.clone(),
            silent: plan.silent,
            id: notice_id(&input),
            group_id: input.project_id.clone(),
        };
        let window = self.window.clone();
        let heard = move |event| match event {
            NoticeEvent::Failed(error) => {
                tracing::warn!("[NOTIFICATION] The OS did not show a notification: {error}");
            }
            NoticeEvent::Clicked => open_from_notice(&window, &input),
        };
        self.notices.show(notice, Rc::new(heard));
        if plan.play_in_window {
            self.window
                .send(ipc::NOTIFICATION_PLAY_SOUND, &[json!(event)]);
        }
    }

    /// `IPC.NOTIFICATION_PICK_SOUND`
    ///
    /// # Errors
    /// For a key that is no event, and when the dialog does not open.
    pub async fn pick_sound(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> Result<CustomSoundPick, Failure> {
        self.sounds.pick(event).await
    }

    /// `IPC.NOTIFICATION_READ_SOUND`
    ///
    /// # Errors
    /// For a key that is no event, and when its file cannot be read.
    pub async fn read_sound(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> Result<Option<Vec<u8>>, Failure> {
        self.sounds.read(event).await
    }
}

impl fmt::Debug for NotificationMessages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NotificationMessages")
            .finish_non_exhaustive()
    }
}
