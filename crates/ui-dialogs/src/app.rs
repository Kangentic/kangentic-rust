//! What the dialogs need of the rest of the app. Whoever starts a window of the system gives one [`DialogsApp`]
//! to its components.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_hooks::use_add_project::AddProjectWindow;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::leftover_processes::LeftoverProcesses;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::{Running, start};
use kangentic_ui_stores_board::pop_out::app::ChangesPanel;

/// The parts of a [`DialogsApp`].
pub struct DialogsParts {
    pub window: Rc<dyn AddProjectWindow>,
    pub configs: Configs,
    pub projects: Projects,
    pub leftovers: LeftoverProcesses,
    pub elsewhere: Rc<dyn Elsewhere>,
}

/// The app, as the dialogs see it. A clone is the same one.
#[derive(Clone)]
pub struct DialogsApp(Rc<DialogsParts>);

impl PartialEq for DialogsApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for DialogsApp {
    type Target = DialogsParts;

    fn deref(&self) -> &DialogsParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_dialogs_app_provider(app: impl FnOnce() -> DialogsApp) -> DialogsApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_dialogs_app() -> DialogsApp {
    use_context::<DialogsApp>()
}

impl DialogsApp {
    #[must_use]
    pub fn new(parts: DialogsParts) -> Self {
        Self(Rc::new(parts))
    }

    /// Runs work up to its first wait at once, and the rest whether or not anybody waits for it. It goes on when
    /// the dialog that started it is gone.
    pub fn start<T: 'static>(&self, work: impl Future<Output = T> + 'static) -> Running<T> {
        start(|rest| self.window.spawn(rest), work)
    }
}

/// What crates that are not here yet own. `open` in `Cargo.toml` names each original.
pub trait Elsewhere {
    /// The time in milliseconds, which moves every `tick_ms`. A hook: `useNow`.
    fn use_now(&self, tick_ms: u32) -> f64;

    /// `<ChangesPanel>`, with the text it shows when nothing changed.
    fn changes_panel(&self, panel: ChangesPanel, empty_message: String) -> Element;
}
