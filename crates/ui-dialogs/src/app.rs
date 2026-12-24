//! What the dialogs need of the rest of the app. Whoever starts a window of the system gives one [`DialogsApp`]
//! to its components.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::GitResolveRefResultOkKind;
use kangentic_ui_hooks::use_add_project::AddProjectWindow;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::leftover_processes::LeftoverProcesses;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::{Board, Running, start};
use kangentic_ui_stores_board::pop_out::app::ChangesPanel;

/// The parts of a [`DialogsApp`].
pub struct DialogsParts {
    pub window: Rc<dyn AddProjectWindow>,
    pub board: Board,
    pub configs: Configs,
    pub hosts: SshHosts,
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

/// A dropdown of the settings, with its options as `option` elements. The chosen one carries `selected`, so with
/// none the browser shows the first, as React does for a value no option has.
pub struct SelectField {
    pub disabled: bool,
    pub onchange: EventHandler<String>,
    /// Of the `select` itself.
    pub class: &'static str,
    /// Of the element around it.
    pub wrapper_class: &'static str,
    /// Go on the `select`, a tip's among them.
    pub attributes: Vec<Attribute>,
    pub options: Element,
}

/// The components other crates own that a field draws. The fields stand on screens that have no [`DialogsApp`].
/// `open` in `Cargo.toml` names each original.
pub trait Pieces {
    /// `<BaseKindIcon>`: what a base names. A branch has an icon only with `shows_branch`.
    fn base_kind_icon(&self, kind: GitResolveRefResultOkKind, size: f64, shows_branch: bool) -> Element;

    /// `<Select>`
    fn select(&self, field: SelectField) -> Element;

    /// `<ReportedError>`: a failure in the words of the program that failed.
    fn reported_error(&self, error: &str, test_id: &'static str) -> Element;
}

/// The root gives one as a context.
#[derive(Clone)]
pub struct DialogPieces(pub Rc<dyn Pieces>);

pub(crate) fn use_dialog_pieces() -> Rc<dyn Pieces> {
    use_context::<DialogPieces>().0
}

/// What crates that are not here yet own. `open` in `Cargo.toml` names each original.
pub trait Elsewhere {
    /// The time in milliseconds, which moves every `tick_ms`. A hook: `useNow`.
    fn use_now(&self, tick_ms: u32) -> f64;

    /// `<ChangesPanel>`, with the text it shows when nothing changed.
    fn changes_panel(&self, panel: ChangesPanel, empty_message: String) -> Element;
}
