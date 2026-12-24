//! What the sounds of notices need from the window.

use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::notifications::ReadSound;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{NotificationConfig, NotificationEventKey};
use kangentic_ui_helpers_board::Registration;
use kangentic_ui_helpers_board::event_sound_player::{OpenSound, SoundHost, SoundSource};
use kangentic_ui_helpers_board::page::{Clock, Spawn};

use super::{MainPage, MainWindowParts};
use crate::app_window::AppStores;

/// The window, as a player of sounds sees it.
pub struct SoundRoom {
    stores: AppStores,
    page: Rc<dyn MainPage>,
}

impl SoundRoom {
    pub(super) fn new(parts: &MainWindowParts) -> Self {
        Self {
            stores: parts.stores.clone(),
            page: Rc::clone(&parts.page),
        }
    }
}

impl Clock for SoundRoom {
    fn now(&self) -> i64 {
        self.stores.window.parts.clock.now()
    }
}

impl Spawn for SoundRoom {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.stores.spawn(work);
    }
}

impl SoundHost for SoundRoom {
    fn notifications(&self) -> NotificationConfig {
        self.stores.configs.get().config.notifications.clone()
    }

    fn read_sound(
        &self,
        event_key: NotificationEventKey,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<u8>>, CaughtError>> {
        let bytes = self.stores.window.ask(ReadSound { event_key });
        bytes
            .map(|answer| answer.map(|bytes| bytes.map(|bytes| bytes.0)))
            .boxed_local()
    }

    fn open(&self, source: SoundSource, on_over: Rc<dyn Fn()>) -> Rc<dyn OpenSound> {
        self.page.open_sound(source, on_over)
    }

    fn after(&self, milliseconds: u64, work: Box<dyn FnOnce()>) -> Registration {
        let timers = Rc::clone(&self.stores.window.parts.timers);
        let timer = timers.set_timeout(milliseconds as f64, work);
        Registration::new(move || timers.clear_timeout(timer))
    }
}
