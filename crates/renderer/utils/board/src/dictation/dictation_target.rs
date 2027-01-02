//! Where dictated text goes: the focused field, the focused Browser pane, or a terminal.

use std::cell::RefCell;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{ActivityState, Session, SessionStatus};

use crate::dictation::text_target::{
    is_password_field, resolve_focused_content_editable, resolve_focused_text_target,
};
use crate::open::{FindSessionForTask, TransientSessionEntry};
use crate::page::Page;
use crate::terminal::focused_sessions::{PanelSessionInput, derive_panel_session_id};

/// The terminal that had the keyboard last. The window keeps one.
#[derive(Debug, Default)]
pub struct LastFocusedTerminal(RefCell<Option<String>>);

impl LastFocusedTerminal {
    /// A terminal with no session leaves the last one.
    pub fn note_terminal_focus(&self, session_id: Option<&str>) {
        if let Some(session_id) = session_id.filter(|id| !id.is_empty()) {
            self.0.replace(Some(session_id.to_owned()));
        }
    }

    #[must_use]
    pub fn session_id(&self) -> Option<String> {
        self.0.borrow().clone()
    }
}

#[must_use]
pub fn is_running_session(sessions: &[Session], session_id: Option<&str>) -> bool {
    session_id.filter(|id| !id.is_empty()).is_some_and(|id| {
        let is_running =
            |session: &Session| session.id == id && session.status == SessionStatus::Running;
        sessions.iter().any(is_running)
    })
}

/// What a window over the board holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowContent<'a> {
    /// A task, with its agent's terminal.
    Task {
        task_id: &'a str,
    },
    /// An earlier conversation, which has no terminal.
    Conversation,
    CommandTerminal {
        slot: &'a str,
    },
}

/// The window that has the focus in its layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FocusedWindow<'a> {
    pub content: WindowContent<'a>,
    /// Mounted but hidden: its user closed it, or it belongs to a project that is not open.
    pub is_dormant: bool,
}

/// One layer of windows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TerminalWindowLayer<'a> {
    /// A layer keeps its windows while the page it is on is closed.
    pub is_mounted: bool,
    pub focused_window_id: Option<&'a str>,
    /// `None` when the layer has no window of that id.
    pub focused_window: Option<FocusedWindow<'a>>,
}

/// Every layer that has windows with terminals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TerminalWindowLayers<'a> {
    pub board: TerminalWindowLayer<'a>,
    pub command: TerminalWindowLayer<'a>,
    pub monitor: TerminalWindowLayer<'a>,
    pub knowledge_graph: TerminalWindowLayer<'a>,
    pub workflows: TerminalWindowLayer<'a>,
}

impl TerminalWindowLayers<'_> {
    /// One text that changes whenever the focus moves to another window (`windowFocusFingerprint`).
    #[must_use]
    pub fn focus_fingerprint(&self) -> String {
        let id = |layer: &TerminalWindowLayer<'_>| {
            layer.focused_window_id.unwrap_or_default().to_owned()
        };
        format!(
            "board:{}|cmd:{}|mon:{}|mem:{}|wf:{}",
            id(&self.board),
            id(&self.command),
            id(&self.monitor),
            id(&self.knowledge_graph),
            id(&self.workflows),
        )
    }
}

/// The app's sessions and windows at one moment.
#[derive(Debug, Clone, Copy)]
pub struct TerminalView<'a> {
    pub layers: TerminalWindowLayers<'a>,
    pub sessions: &'a [Session],
    pub session_activity: &'a IndexMap<String, ActivityState>,
    /// The bottom panel's tab.
    pub active_session_id: Option<&'a str>,
    pub command_bar_visible: bool,
    /// The Command Terminals of every project.
    pub transient_sessions: &'a IndexMap<String, TransientSessionEntry>,
    pub current_project_id: Option<&'a str>,
    /// The tasks of the project's other boards, whose terminals have no tab in the bottom panel.
    pub other_board_task_ids: Option<&'a IndexSet<String>>,
    pub find_session_for_task: FindSessionForTask,
}

/// The terminal of the focused window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusedWindowTerminal {
    /// `None` when the window has no session.
    pub session_id: Option<String>,
}

/// The terminal of the window that has the focus, from the layer on top down. `None` when no window with a
/// terminal has it.
#[must_use]
pub fn resolve_focused_window_terminal(view: &TerminalView<'_>) -> Option<FocusedWindowTerminal> {
    let layers = &view.layers;
    let top_down = [
        layers.command,
        layers.monitor,
        layers.knowledge_graph,
        layers.workflows,
        layers.board,
    ];
    top_down.into_iter().find_map(|layer| {
        let has_focus = layer.focused_window_id.is_some_and(|id| !id.is_empty());
        let window = layer
            .focused_window
            .filter(|_| layer.is_mounted && has_focus)?;
        if window.is_dormant {
            return None;
        }
        let session_id = match window.content {
            WindowContent::Conversation => return None,
            WindowContent::CommandTerminal { .. } if !view.command_bar_visible => return None,
            WindowContent::CommandTerminal { slot } => {
                resolve_focused_command_session_id(view, Some(slot))
            }
            WindowContent::Task { task_id } => (view.find_session_for_task)(view.sessions, task_id)
                .map(|session| session.id.clone()),
        };
        Some(FocusedWindowTerminal { session_id })
    })
}

/// The session in a slot of the open project's Command Terminal, while that is on the screen.
#[must_use]
pub fn resolve_focused_command_session_id(
    view: &TerminalView<'_>,
    slot: Option<&str>,
) -> Option<String> {
    let project_id = view
        .current_project_id
        .filter(|_| view.command_bar_visible)?;
    let slot = slot.filter(|slot| !slot.is_empty() && !project_id.is_empty())?;
    let mut entries = view.transient_sessions.values();
    let entry = entries.find(|entry| entry.project_id == project_id && entry.slot == slot)?;
    Some(entry.session_id.clone())
}

/// Where dictated text goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictationTarget<PageElement> {
    Terminal {
        session_id: String,
    },
    /// A field.
    Input {
        element: PageElement,
    },
    /// An editor made of ordinary elements.
    ContentEditable {
        element: PageElement,
    },
    /// A Browser pane's page.
    Guest {
        webview: PageElement,
    },
    /// A password field has the focus. Dictation can send what it hears to a server, so nothing goes there,
    /// and nothing goes to a terminal instead.
    RefusedPassword,
}

/// Finds where dictated text goes now. `None` when nothing can take it.
///
/// A window that shows one part of the app by itself has no bottom panel, so its panel is not looked at.
#[must_use]
pub fn resolve_dictation_target<CurrentPage: Page>(
    page: &CurrentPage,
    view: &TerminalView<'_>,
    last_focused: &LastFocusedTerminal,
    is_pop_out_window: bool,
) -> Option<DictationTarget<CurrentPage::Element>> {
    use crate::page::Element;
    let active = page.active_element();
    if is_password_field(active.as_ref()) {
        return Some(DictationTarget::RefusedPassword);
    }
    if let Some(element) = resolve_focused_text_target(active.clone()) {
        return Some(DictationTarget::Input { element });
    }
    if let Some(element) = resolve_focused_content_editable(active.clone()) {
        return Some(DictationTarget::ContentEditable { element });
    }
    if let Some(webview) = active.filter(|active| active.tag_name() == "WEBVIEW") {
        return Some(DictationTarget::Guest { webview });
    }
    let running = |session_id: Option<String>| {
        session_id.filter(|session_id| is_running_session(view.sessions, Some(session_id)))
    };
    let panel = || {
        let input = PanelSessionInput {
            active_session_id: view.active_session_id,
            sessions: view.sessions,
            current_project_id: view.current_project_id,
            session_activity: view.session_activity,
            owned_session_ids: None,
            other_board_task_ids: view.other_board_task_ids,
            panel_shows_terminal: true,
        };
        derive_panel_session_id(&input)
            .filter(|_| !is_pop_out_window)
            .map(str::to_owned)
    };
    running(resolve_focused_window_terminal(view).and_then(|terminal| terminal.session_id))
        .or_else(|| running(last_focused.session_id()))
        .or_else(|| running(panel()))
        .map(|session_id| DictationTarget::Terminal { session_id })
}
