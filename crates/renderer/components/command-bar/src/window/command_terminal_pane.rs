//! The terminal of one session in a window of the Command Terminal.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    Number, OrUnknown, PastedImageCapability, TerminalColorOverrides, TerminalCursorStyle,
};
use kangentic_ui_common::overlays::launch_overlay::LaunchOverlay;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::terminal::use_deferred_terminal_init::{
    TerminalInitCallbacks, use_deferred_terminal_init,
};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkBrowser;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::command_terminal_page::use_command_terminal_page;
use crate::elsewhere::{
    MayTakeArrivalFocus, TerminalHandle, TerminalOptions, TerminalRefit, UsedTerminal,
};

/// The size of the terminal a window shows now, for a start in its place. A clone is the same one.
#[derive(Clone, Default)]
pub struct TerminalGrid(Rc<RefCell<Option<TerminalHandle>>>);

impl PartialEq for TerminalGrid {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl TerminalGrid {
    /// The columns and the rows, or `None` while no terminal shows.
    #[must_use]
    pub fn now(&self) -> Option<(Number, Number)> {
        let terminal = self.0.borrow().clone();
        terminal.and_then(|terminal| terminal.grid())
    }
}

/// The Browser pane a link of the terminal opens in. Two are the same only when they are one value.
#[derive(Clone)]
pub struct LinkBrowser(pub Rc<dyn TerminalLinkBrowser>);

impl PartialEq for LinkBrowser {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }
}

/// `config.terminal`, as far as it is about the look.
#[derive(Clone, PartialEq)]
struct TerminalLook {
    font_family: String,
    font_size: Number,
    line_height: Option<Number>,
    cursor_style: OrUnknown<TerminalCursorStyle>,
    colors: TerminalColorOverrides,
}

#[component]
pub fn CommandTerminalPane(
    session_id: String,
    is_maximized: bool,
    /// Whether the agent has drawn something. Until then its start is covered.
    ready: bool,
    launch_label: String,
    grid: TerminalGrid,
    #[props(!optional)] link_browser: Option<LinkBrowser>,
) -> Element {
    let page = use_command_terminal_page();
    let look = use_store(page.configs.store(), |state| {
        let terminal = &state.config.terminal;
        TerminalLook {
            font_family: terminal.font_family.clone(),
            font_size: terminal.font_size,
            line_height: terminal.line_height,
            cursor_style: terminal.cursor_style.clone(),
            colors: terminal.colors.clone(),
        }
    });
    let project_agent = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref()?;
        Some(project.default_agent.clone())
    });
    let paste_image_capability = use_store(page.configs.store(), move |state| {
        let mut agents = state.agent_list.iter();
        let agent = agents.find(|agent| Some(&agent.name) == project_agent.as_ref())?;
        Some(PastedImageCapability {
            pasted_image_native_extensions: agent.pasted_image_native_extensions.clone(),
            pasted_image_reference_template: agent.pasted_image_reference_template.clone(),
        })
    });
    let shell_name = use_store(page.sessions.store(), {
        let session_id = session_id.clone();
        move |state| {
            let session = state
                .sessions
                .iter()
                .find(|session| session.id == session_id)?;
            Some(session.shell.clone())
        }
    });
    let may_focus: MayTakeArrivalFocus = Rc::new({
        let (page, session_id) = (page.clone(), session_id.clone());
        move |site, element| {
            page.others
                .may_take_arrival_focus(&session_id, site, element)
        }
    });

    let pane = use_element_ref();
    let mut is_mounted = use_signal(|| false);
    let UsedTerminal {
        terminal,
        made_with,
    } = page.others.use_terminal(TerminalOptions {
        session_id: session_id.clone(),
        font_family: look.font_family,
        font_size: look.font_size,
        line_height: look.line_height,
        cursor_style: look.cursor_style,
        colors: look.colors,
        shell_name: shell_name.clone(),
        paste_image_capability: paste_image_capability.clone(),
        may_take_arrival_focus: Rc::clone(&may_focus),
        link_browser: link_browser.map(|browser| browser.0),
    });
    let file_drop = page.others.use_file_drop_overlay(
        &session_id,
        &terminal,
        shell_name,
        paste_image_capability,
    );
    use_effect_on(ready, {
        let terminal = terminal.clone();
        move |ready| terminal.suppress_data(!ready)
    });
    use_effect_on((), {
        let terminal = terminal.clone();
        move |()| {
            grid.0.replace(Some(terminal));
            Subscription::new(move || drop(grid.0.take()))
        }
    });
    let now = {
        let pane = pane.clone();
        move || {
            pane.get()
                .and_then(|pane| pane.dyn_into::<HtmlElement>().ok())
        }
    };
    // Read on its own: before the pane is mounted there is nothing to filter, and the mount has to draw this again.
    let has_pane = is_mounted();
    let shown = now().filter(|_| has_pane);
    let is_initialized = use_deferred_terminal_init(
        shown.clone(),
        made_with,
        {
            let (terminal, now) = (terminal.clone(), now.clone());
            move || {
                if let Some(pane) = now() {
                    terminal.init(&pane);
                }
            }
        },
        TerminalInitCallbacks {
            on_init: Some(Rc::new({
                let terminal = terminal.clone();
                move || {
                    terminal.fit();
                    if may_focus(ArrivalFocusSite::DeferredInit, now().as_ref()) {
                        terminal.focus();
                    }
                }
            })),
            on_cleanup: None,
            steps_back: false,
        },
    );
    let was_ready = use_hook(|| Rc::new(Cell::new(ready)));
    use_effect_on(ready, {
        let (terminal, is_initialized) = (terminal.clone(), Rc::clone(&is_initialized));
        move |ready| {
            // What the start printed was thrown away.
            if !was_ready.replace(*ready) && *ready && is_initialized.get() {
                terminal.reload_scrollback();
            }
        }
    });
    page.others.use_terminal_refit(TerminalRefit {
        pane: shown,
        is_initialized: Rc::clone(&is_initialized),
        terminal: terminal.clone(),
    });
    let was_maximized = use_hook(|| Rc::new(Cell::new(is_maximized)));
    use_effect_on(is_maximized, {
        let terminal = terminal.clone();
        move |is_maximized| {
            if was_maximized.replace(*is_maximized) != *is_maximized && is_initialized.get() {
                terminal.focus();
            }
        }
    });

    let find_bar = page.others.terminal_find_bar(&terminal, &session_id, &pane);
    rsx! {
        div {
            class: "relative h-full",
            "data-testid": "command-bar-terminal-pane",
            "data-terminal-host": "true",
            "data-session-id": session_id,
            {file_drop}
            div {
                onmounted: move |event| {
                    pane.keep(&event);
                    is_mounted.set(true);
                },
                class: "h-full",
                "data-testid": "command-bar-terminal",
            }
            {find_bar}
            if !ready {
                LaunchOverlay { label: launch_label }
            }
        }
    }
}
