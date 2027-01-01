//! The terminal of one agent, with what covers it until the agent shows.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_shared_types::{PastedImageCapability, Session, SessionStatus, Swimlane, Task};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::launch_overlay::LaunchOverlay;
use kangentic_ui_common::page::{Frame, Timeout};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::terminal::use_deferred_terminal_init::{
    TerminalInitCallbacks, use_deferred_terminal_init,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::SessionState;
use kangentic_ui_utils_board::board::task_progress::{TaskSessions, terminal_overlay_label};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::terminal::terminal_init_queue::TerminalInitQueue;
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkBrowser;

use crate::file_drop_overlay::FileDropOverlay;
use crate::open::{TerminalOptions, TerminalRefit, UsedTerminal};
use crate::terminal_find_bar::TerminalFindBar;
use crate::terminal_look::{use_may_focus_on_arrival, use_pane_element, use_terminal_look};
use crate::terminals_page::use_terminals_page;

const FIT_DELAY_MS: i32 = 100;

/// The Browser pane a link of the terminal opens in. Two are the same only when they are one value.
#[derive(Clone)]
pub struct LinkBrowser(pub Rc<dyn TerminalLinkBrowser>);

impl PartialEq for LinkBrowser {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }
}

/// `sessions.find((session) => session.id === sessionId)`
pub(crate) fn session_of<'a>(
    state: &'a SessionState,
    session_id: &str,
) -> Option<&'a Shared<Session>> {
    state
        .sessions
        .iter()
        .find(|session| session.id == session_id)
}

/// The label of `useTerminalOverlay`. The text follows the language, so it is made at each drawing.
fn use_overlay_label(task_id: &str, session_id: &str) -> String {
    let of = (task_id.to_owned(), session_id.to_owned());
    let (pending_command, session) = use_shown(&SESSIONS, of, |state, (task_id, session_id)| {
        let pending_command = state.pending_command_label.get(task_id).cloned();
        (pending_command, session_of(state, session_id).cloned())
    });
    let (task, swimlane) = use_shown(&BOARD, session_id.to_owned(), |state, session_id| {
        let has_session =
            |task: &&Shared<Task>| task.session_id.as_deref() == Some(session_id.as_str());
        let task = state.tasks.iter().find(has_session);
        let is_lane =
            |lane: &&Shared<Swimlane>| task.is_some_and(|task| task.swimlane_id == lane.id);
        (task.cloned(), state.swimlanes.iter().find(is_lane).cloned())
    });
    let one = |label: String| IndexMap::from([(task_id.to_owned(), label)]);
    let sessions: Vec<Session> = session
        .iter()
        .map(|session| Session::clone(session))
        .collect();
    let tasks: Vec<Task> = task.iter().map(|task| Task::clone(task)).collect();
    let swimlanes: Vec<Swimlane> = swimlane.iter().map(|lane| Swimlane::clone(lane)).collect();
    let state = TaskSessions {
        sessions: &sessions,
        session_by_task_id: &IndexMap::new(),
        session_usage: &IndexMap::new(),
        session_activity: &IndexMap::new(),
        spawn_progress: &IndexMap::new(),
        pending_command_label: &pending_command.map(one).unwrap_or_default(),
    };
    terminal_overlay_label(&state, &tasks, &swimlanes, task_id, session_id)
}

/// What a tab reads of its session.
#[derive(Clone, PartialEq)]
struct TabSession {
    has_agent_on_screen: bool,
    status: Option<SessionStatus>,
    shell: Option<String>,
    task_id: Option<String>,
}

#[component]
pub fn TerminalTab(
    session_id: String,
    task_id: String,
    active: bool,
    #[props(default)] release_escape_when_pointer_outside: bool,
    #[props(default)] defer_container_resize: bool,
    #[props(default)] immediate_panel_resize: bool,
    /// Whether nobody asked for this terminal, so that one the user opened is built and shown before it.
    #[props(default)]
    steps_back: bool,
    #[props(default)] link_browser: Option<LinkBrowser>,
) -> Element {
    let page = use_terminals_page();
    let others = Rc::clone(page.terminals());
    let look = use_terminal_look();
    let session = use_shown(&SESSIONS, session_id.clone(), |state, session_id| {
        let session = session_of(state, session_id);
        TabSession {
            has_agent_on_screen: state.session_first_output.get(session_id) == Some(&true),
            status: session.map(|session| session.status),
            shell: session.map(|session| session.shell.clone()),
            task_id: session.map(|session| session.task_id.clone()),
        }
    });
    let session_agent = use_shown(&BOARD, session.task_id.clone(), |board, task_id| {
        let task = board
            .tasks
            .iter()
            .find(|task| Some(&task.id) == task_id.as_ref())?;
        task.agent.clone()
    });
    let agent_list = use_store(page.configs.store(), |state| state.agent_list.clone());
    let agent = agent_list
        .iter()
        .find(|agent| Some(&agent.name) == session_agent.as_ref());
    let paste_image_capability = agent.map(|agent| PastedImageCapability {
        pasted_image_native_extensions: agent.pasted_image_native_extensions.clone(),
        pasted_image_reference_template: agent.pasted_image_reference_template.clone(),
    });
    let overlay_label = use_overlay_label(&task_id, &session_id);
    let pending_command_label = use_shown(&SESSIONS, task_id.clone(), |state, task_id| {
        state.pending_command_label.get(task_id).cloned()
    });
    let is_ready = session.has_agent_on_screen || session.status == Some(SessionStatus::Exited);
    let mut replay_settled = use_signal(|| false);
    let may_focus = use_may_focus_on_arrival(&session_id);
    let pane = use_pane_element();
    let inits = use_context::<Rc<TerminalInitQueue>>();
    let arriving = use_hook(|| {
        let arriving = (!steps_back).then(|| inits.arriving());
        Rc::new(RefCell::new(arriving))
    });
    let on_scrollback_settled = use_callback(move |()| {
        replay_settled.set(true);
        let shown = arriving.take();
        drop(shown);
    });
    let UsedTerminal {
        terminal,
        made_with,
    } = others.use_terminal(TerminalOptions {
        session_id: session_id.clone(),
        font_family: look.font_family,
        font_size: look.font_size,
        line_height: look.line_height,
        cursor_style: look.cursor_style,
        colors: look.colors,
        shell_name: session.shell.clone(),
        release_escape_when_pointer_outside,
        paste_image_capability: paste_image_capability.clone(),
        on_scrollback_settled: Some(on_scrollback_settled),
        may_take_arrival_focus: Rc::clone(&may_focus),
        link_browser: link_browser.map(|browser| browser.0),
    });
    use_effect_on(is_ready, {
        let terminal = terminal.clone();
        move |is_ready| terminal.suppress_data(!is_ready)
    });
    let is_initialized = use_deferred_terminal_init(
        pane.shown(),
        made_with,
        {
            let (terminal, pane) = (terminal.clone(), pane.clone());
            move || {
                if let Some(pane) = pane.now() {
                    terminal.init(&pane);
                }
            }
        },
        TerminalInitCallbacks {
            steps_back,
            ..TerminalInitCallbacks::default()
        },
    );

    let was_ready = use_hook(|| Rc::new(Cell::new(is_ready)));
    use_effect_on((is_ready, task_id.clone(), pending_command_label), {
        let (terminal, is_initialized) = (terminal.clone(), Rc::clone(&is_initialized));
        move |(is_ready, task_id, pending_command_label)| {
            let was_ready = was_ready.replace(*is_ready);
            if !is_ready || was_ready {
                return;
            }
            if is_initialized.get() {
                terminal.reload_scrollback(false);
            }
            let is_pending = pending_command_label
                .as_ref()
                .is_some_and(|label| !label.is_empty());
            if !task_id.is_empty() && is_pending {
                page.session_replica.clear_pending_command_label(task_id);
            }
        }
    });

    // From when the pane is in the page. In the original it already is when this effect runs, and here a frame that
    // was asked for before that would come before the terminal is made.
    let is_shown = active && pane.shown().is_some();
    use_effect_on((is_shown, session_id.clone()), {
        let (terminal, is_initialized, pane) =
            (terminal.clone(), Rc::clone(&is_initialized), pane.clone());
        move |(is_shown, _)| {
            is_shown.then(|| {
                let fit = {
                    let (terminal, is_initialized) = (terminal.clone(), Rc::clone(&is_initialized));
                    move || {
                        if is_initialized.get() && !terminal.is_scrollback_pending() {
                            terminal.fit();
                        }
                    }
                };
                let delayed_fit = Timeout::new(FIT_DELAY_MS, fit.clone());
                let first_frame = Frame::new(move || {
                    fit();
                    if is_initialized.get()
                        && may_focus(ArrivalFocusSite::TabInit, pane.now().as_ref())
                    {
                        terminal.focus();
                    }
                });
                (first_frame, delayed_fit)
            })
        }
    });

    let on_deferred_resize_settled = use_callback({
        let terminal = terminal.clone();
        move |()| terminal.reload_scrollback(true)
    });
    others.use_terminal_refit(TerminalRefit {
        pane: pane.shown(),
        is_initialized,
        terminal: terminal.clone(),
        enabled: active,
        defer_container_resize,
        immediate_panel_resize,
        on_deferred_resize_settled: Some(on_deferred_resize_settled),
    });
    let drop = others.use_terminal_file_drop(
        &session_id,
        &terminal,
        session.shell,
        paste_image_capability,
    );

    let background = use_outside().terminal_colors().background;
    let element = pane.element.clone();
    rsx! {
        div {
            "data-testid": "terminal-tab-container",
            "data-terminal-host": "true",
            class: "h-full w-full relative",
            background_color: "{background}",
            div { onmounted: move |event| pane.keep(&event), class: "h-full w-full" }
            FileDropOverlay { drop }
            TerminalFindBar { terminal, session_id, pane: element }
            // Hides the replay of what the agent printed before.
            if !replay_settled() {
                div {
                    "data-testid": "terminal-replay-veil",
                    class: "pointer-events-none absolute inset-0 z-10",
                    background_color: "{background}",
                }
            }
            if !is_ready {
                LaunchOverlay { label: overlay_label }
            }
        }
    }
}
