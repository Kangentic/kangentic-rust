//! What the tabs need besides what the panel around them has. The app gives one [`SettingsTabsApp`] to its
//! components, next to its `StatsAccountsApp`. A test gives fakes.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::Push;
use kangentic_i18n::Locale;
use kangentic_shared_types::{
    AppConfig, BoardPromptFiles, GitDiffScope, NotificationEventKey, NotificationSound, OrUnknown, Project,
};
use kangentic_ui_backlog::asking::go_on;
use kangentic_ui_hooks::knowledge_graph_support::Computer;
use kangentic_ui_stores::dictation::DictationState;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::mobile::Mobile;
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::{Running, Shared, Store};
use kangentic_ui_stores_board::board::Board;
use kangentic_ui_stores_board::pop_out::app::Pushes;
use kangentic_ui_stores_board::screen::{Life, Screens};
use serde_json::Value;

use crate::terminal_tab::TerminalColorKey;

/// The parts of a [`SettingsTabsApp`].
pub struct SettingsTabsParts {
    /// `platform` and `arch` of `window.electronAPI`.
    pub computer: Computer,
    /// `__KANGENTIC_DEV__`: a development build.
    pub is_dev: bool,
    /// `dev.isEphemeralPreview`
    pub is_ephemeral_preview: bool,
    /// `preview_event_sound` of the one player the window has, which plays the notifications too.
    pub preview_event_sound: Rc<dyn Fn(NotificationEventKey, NotificationSound)>,
    pub board: Board,
    /// The dictation of this window, for how far a download has got.
    pub dictation: Store<DictationState>,
    /// The paired phones, and pairing one.
    pub mobile: Mobile,
    /// The computers reached over SSH.
    pub ssh: SshHosts,
    /// What main tells the window by itself.
    pub pushes: Rc<dyn Pushes>,
    /// Makes the ids of the shortcuts and prompts that are added.
    pub ids: Rc<dyn IdWindow>,
    pub open: Rc<dyn OpenTabParts>,
}

/// The app, as the code of the tabs sees it. A clone is the same one.
#[derive(Clone)]
pub struct SettingsTabsApp(Rc<SettingsTabsParts>);

impl SettingsTabsApp {
    #[must_use]
    pub fn new(parts: SettingsTabsParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Hears a push until `life` ends. The listener may change what the screens show.
    pub(crate) fn hear<Message: Push>(&self, life: &Life, listener: impl Fn(Message) + 'static) {
        let screens = Screens::here();
        let hear = move |push: Value| {
            let _screens = screens.enter();
            match serde_json::from_value(push) {
                Ok(push) => listener(push),
                Err(error) => tracing::error!(method = Message::METHOD, %error, "a push could not be read"),
            }
        };
        life.keep(self.pushes.hear(Message::CHANNEL, Box::new(hear)));
    }
}

impl PartialEq for SettingsTabsApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for SettingsTabsApp {
    type Target = SettingsTabsParts;

    fn deref(&self) -> &SettingsTabsParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_settings_tabs_app_provider(app: impl FnOnce() -> SettingsTabsApp) -> SettingsTabsApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_settings_tabs_app() -> SettingsTabsApp {
    use_context::<SettingsTabsApp>()
}

/// What `useProjectRelocation` gives.
#[derive(Clone, PartialEq)]
pub struct ProjectRelocation {
    /// Asks for a folder, and then whether to move this project there.
    pub request_move: Callback<Shared<Project>>,
    /// The question and the progress, to draw in the caller.
    pub dialog: Element,
}

/// What another crate has. An answer that is written here is a quiet one, for a page without that crate. A
/// function whose name starts with `use_` is a hook, so call it on every draw.
pub trait OpenTabParts {
    /// `useProjectRelocation`. It calls `onrelocated` with the project as it is after the move.
    fn use_project_relocation(&self, onrelocated: Callback<Shared<Project>>) -> ProjectRelocation {
        let _ = onrelocated;
        ProjectRelocation {
            request_move: use_callback(|_| {}),
            dialog: VNode::empty(),
        }
    }

    /// `useProjectBoardPromptFiles`: the prompts in the files of the project with this path, and `None` until
    /// they are read. The files keep their identity as long as nothing in them changed.
    fn use_project_board_prompt_files(&self, project_path: &str) -> Option<Shared<BoardPromptFiles>>;

    /// `useLanguageRestart`: starts the app again in this language. It is over when that failed.
    fn use_language_restart(&self) -> Callback<Locale, Running<()>> {
        use_callback(|_| go_on(async {}))
    }

    /// Draws `LanguageRestartDialog`, which asks whether to start again in `locale`.
    fn language_restart_dialog(
        &self,
        locale: Locale,
        onconfirm: EventHandler<()>,
        oncancel: EventHandler<()>,
    ) -> Element {
        let _ = (locale, onconfirm, oncancel);
        VNode::empty()
    }

    /// Draws `DevToolsSections`, which only a development build has.
    fn dev_tools_sections(&self, global_config: Shared<AppConfig>) -> Element {
        let _ = global_config;
        VNode::empty()
    }

    /// `TERMINAL_DEFAULT_COLORS`: the color a terminal has when none is chosen, such as `#0c0c0c`.
    fn terminal_default_color(&self, key: TerminalColorKey) -> &'static str;

    /// `toLiveScope`: the scope the Changes panel shows for a saved one.
    fn to_live_scope(&self, saved: &OrUnknown<GitDiffScope>) -> GitDiffScope;
}
