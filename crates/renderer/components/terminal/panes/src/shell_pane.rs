//! A plain shell beside an agent, with its folder above it.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{PopOutDescriptor, PopOutTaskParams};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_hooks::terminal::use_deferred_terminal_init::{
    TerminalInitCallbacks, use_deferred_terminal_init,
};
use kangentic_ui_kit::icon::{CHEVRONS_LEFT_RIGHT, CHEVRONS_RIGHT_LEFT, FOLDER};
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_pop_out::detachable_surface_header::DetachableSurfaceHeader;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::PaneViewMode;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;

use crate::file_drop_overlay::FileDropOverlay;
use crate::open::{TerminalOptions, TerminalRefit, UsedTerminal};
use crate::terminal_find_bar::TerminalFindBar;
use crate::terminal_look::{use_may_focus_on_arrival, use_pane_element, use_terminal_look};
use crate::terminal_tab::session_of;
use crate::terminals_page::use_terminals_page;

fn header_button(
    label: String,
    icon: IconData,
    test_id: &'static str,
    onclick: EventHandler<()>,
) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    onclick: move |_| onclick.call(()),
                    "aria-label": label.clone(),
                    class: "p-1.5 rounded text-fg-muted hover:text-fg hover:bg-surface-hover transition-colors",
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 16.0 }
                }
            },
        }
    }
}

#[component]
pub fn ShellPane(
    session_id: String,
    /// How the pane shares its window. `None` where it cannot be made larger.
    panel_mode: Option<PaneViewMode>,
    onexpand: Option<EventHandler<()>>,
    oncollapse: Option<EventHandler<()>>,
    /// The window of its own it can move to.
    pop_out_params: Option<PopOutTaskParams>,
) -> Element {
    let cwd = use_shown(&SESSIONS, session_id.clone(), |state, session_id| {
        session_of(state, session_id)
            .map(|session| session.cwd.clone())
            .unwrap_or_default()
    });
    let control = match (panel_mode, onexpand, oncollapse) {
        (Some(PaneViewMode::Split), Some(onexpand), _) => Some(header_button(
            t!("Expand shell"),
            CHEVRONS_LEFT_RIGHT,
            "shell-expand",
            onexpand,
        )),
        (Some(PaneViewMode::Expanded), _, Some(oncollapse)) => Some(header_button(
            t!("Collapse to split view"),
            CHEVRONS_RIGHT_LEFT,
            "shell-collapse",
            oncollapse,
        )),
        _ => None,
    };
    let identity = rsx! {
        Icon { icon: FOLDER, size: 14.0, class: "text-fg-muted flex-shrink-0" }
        Tooltip {
            label: cwd.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "text-xs font-medium text-fg-secondary truncate",
                    "data-testid": "shell-cwd",
                    ..tip,
                    "{cwd}"
                }
            },
        }
    };
    rsx! {
        div {
            class: "flex flex-col h-full min-h-0",
            "data-testid": "shell-pane",
            "data-session-id": "{session_id}",
            if let Some(params) = pop_out_params {
                DetachableSurfaceHeader { descriptor: PopOutDescriptor::Shell(params), actions: control, {identity} }
            } else {
                div { class: "flex items-center gap-1.5 px-3 py-1.5 border-b border-edge flex-shrink-0 min-w-0", {identity} }
            }
            div { class: "flex-1 min-h-0",
                // A list of one, so another session gets another terminal.
                for session_id in [session_id.clone()] {
                    ShellTerminal { key: "{session_id}", session_id }
                }
            }
        }
    }
}

#[component]
fn ShellTerminal(session_id: String) -> Element {
    let page = use_terminals_page();
    let others = Rc::clone(page.terminals());
    let look = use_terminal_look();
    let shell_name = use_shown(&SESSIONS, session_id.clone(), |state, session_id| {
        session_of(state, session_id).map(|session| session.shell.clone())
    });
    use_effect_on(session_id.clone(), move |session_id| {
        page.sessions
            .set(|state| state.register_shell_pane_mount(session_id));
        let (sessions, session_id) = (page.sessions.clone(), session_id.clone());
        Subscription::new(move || {
            sessions.set(|state| state.release_shell_pane_mount(&session_id));
        })
    });
    let may_focus = use_may_focus_on_arrival(&session_id);
    let pane = use_pane_element();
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
        shell_name: shell_name.clone(),
        release_escape_when_pointer_outside: false,
        paste_image_capability: None,
        on_scrollback_settled: None,
        may_take_arrival_focus: Rc::clone(&may_focus),
        link_browser: None,
    });
    let drop = others.use_terminal_file_drop(&session_id, &terminal, shell_name, None);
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
            on_init: Some(Rc::new({
                let (terminal, pane) = (terminal.clone(), pane.clone());
                move || {
                    terminal.fit();
                    if may_focus(ArrivalFocusSite::DeferredInit, pane.now().as_ref()) {
                        terminal.focus();
                    }
                }
            })),
            on_cleanup: None,
            steps_back: false,
        },
    );
    others.use_terminal_refit(TerminalRefit {
        pane: pane.shown(),
        is_initialized,
        terminal: terminal.clone(),
        enabled: true,
        defer_container_resize: false,
        immediate_panel_resize: true,
        on_deferred_resize_settled: None,
    });
    let background = use_outside().terminal_colors().background;
    let element = pane.element.clone();
    rsx! {
        div {
            class: "relative h-full",
            "data-testid": "shell-terminal-pane",
            "data-terminal-host": "true",
            "data-session-id": "{session_id}",
            background_color: "{background}",
            FileDropOverlay { drop }
            div {
                onmounted: move |event| pane.keep(&event),
                class: "h-full",
                "data-testid": "shell-terminal",
            }
            TerminalFindBar { terminal, session_id: session_id.clone(), pane: element }
        }
    }
}
