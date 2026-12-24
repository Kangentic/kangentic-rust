//! What the sidebar and the board's dialogs need of the rest of the app. Whoever starts the window gives one
//! [`SidebarApp`] to its components.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_stores::config::Configs;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::{Board, Store};
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;

/// The parts of a [`SidebarApp`].
pub struct SidebarParts {
    pub board: Board,
    pub projects: Projects,
    pub configs: Configs,
    pub hosts: SshHosts,
    pub toasts: Toasts,
    pub sessions: Store<SessionState>,
    pub elsewhere: Rc<dyn Elsewhere>,
}

/// The app, as this crate sees it. A clone is the same one.
#[derive(Clone)]
pub struct SidebarApp(Rc<SidebarParts>);

impl PartialEq for SidebarApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for SidebarApp {
    type Target = SidebarParts;

    fn deref(&self) -> &SidebarParts {
        &self.0
    }
}

impl SidebarApp {
    #[must_use]
    pub fn new(parts: SidebarParts) -> Self {
        Self(Rc::new(parts))
    }
}

/// Gives the app to every component below.
pub fn use_sidebar_app_provider(app: impl FnOnce() -> SidebarApp) -> SidebarApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_sidebar_app() -> SidebarApp {
    use_context::<SidebarApp>()
}

/// A dropdown of the settings, with its options as `option` elements. The chosen one carries `selected`.
pub struct SelectField {
    pub disabled: bool,
    pub onchange: EventHandler<String>,
    /// Of the `select` itself.
    pub class: &'static str,
    /// Of the element around it.
    pub wrapper_class: &'static str,
    pub chevron_size: f64,
    /// Where the arrow stands.
    pub chevron_class: &'static str,
    /// Go on the `select`, a tip's among them.
    pub attributes: Vec<Attribute>,
    pub options: Element,
}

/// A switch of the settings.
pub struct ToggleSwitchField {
    pub checked: bool,
    pub onchange: EventHandler<bool>,
    pub disabled: bool,
    /// Says that the value is real, and not one that cannot be had. `disabled` is what stops a click.
    pub read_only: bool,
    pub aria_label: String,
    pub test_id: Option<String>,
    /// Its tip while it is disabled.
    pub disabled_reason: Option<String>,
}

/// The components that crates which are not here yet own. `open` in `Cargo.toml` names each original.
pub trait Elsewhere {
    /// `<CommandTerminalIcon>`
    fn command_terminal_icon(&self, tone: CommandTerminalTone, size: f64, test_id: String) -> Element;

    /// `<Select>`
    fn select(&self, field: SelectField) -> Element;

    /// `<ToggleSwitch>`
    fn toggle_switch(&self, field: ToggleSwitchField) -> Element;
}
