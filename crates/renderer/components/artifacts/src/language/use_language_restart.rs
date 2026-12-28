use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{Locale, t};
use kangentic_shared_domain::i18n::app_locale;
use kangentic_ui_stores::Running;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;

use crate::app::{ArtifactsApp, use_artifacts_app};
use crate::messages::SetLanguageAndRestart;

/// Restarts the app in another language. One restart at a time: a second press while one is on its way does
/// nothing.
#[derive(Clone)]
pub struct LanguageRestart {
    app: ArtifactsApp,
    is_on_its_way: Rc<Cell<bool>>,
}

impl LanguageRestart {
    #[must_use]
    pub fn new(app: ArtifactsApp) -> Self {
        Self {
            app,
            is_on_its_way: Rc::default(),
        }
    }

    /// Ends when the restart failed or was not needed. The app is gone otherwise.
    pub fn restart(&self, locale: Locale) -> Running<()> {
        let this = self.clone();
        let is_second = this.is_on_its_way.replace(true);
        let asked = (!is_second).then(|| {
            this.app.ask(SetLanguageAndRestart {
                locale: app_locale(locale),
            })
        });
        self.app.start(async move {
            let Some(asked) = asked else { return };
            if asked.await.is_ok() {
                drop(this.app.configs.load_config());
            } else {
                this.app.toasts.add_toast(NewToast::timed(
                    ToastVariant::Error,
                    t!("Couldn't restart"),
                    t!("Restart Kangentic to apply the change."),
                ));
            }
            this.is_on_its_way.set(false);
        })
    }
}

/// [`LanguageRestart`] for one component.
pub fn use_language_restart() -> LanguageRestart {
    let app = use_artifacts_app();
    use_hook(|| LanguageRestart::new(app))
}
