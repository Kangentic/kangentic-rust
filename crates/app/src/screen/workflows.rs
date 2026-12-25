//! What the Workflows page takes from the other screens: the terminal of its agent, and the windows of its tasks.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{AgentDetectionInfo, PastedImageCapability, Session};
use kangentic_ui_app::hooks::use_terminal as app_terminal;
use kangentic_ui_app::hooks::use_terminal_file_drop::DropTarget;
use kangentic_ui_app::hooks::use_terminal_refit::{RefitOptions, RefitTerminal};
use kangentic_ui_app::hooks::use_workflow_agent_working::{select_agent_session, use_workflow_agent_working};
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_helpers_board::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_helpers_text::terminal_find::TerminalFind;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_terminals::file_drop_overlay::FileDropOverlay;
use kangentic_ui_terminals::monitor_detail_layer::MonitorDetailContent;
use kangentic_ui_terminals::terminal_find_bar::TerminalFindBar;
use kangentic_ui_windows::TaskDetailRenderInput;
use kangentic_ui_workflows::open::{
    TerminalFileDrop, TerminalHandle, TerminalOptions, TerminalRefit, WorkflowsOthers,
};
use wasm_bindgen::JsCast as _;
use web_sys::HtmlElement;

use super::app::Links;
use super::terminals::{FoundTerminal, use_drop_onto, use_pane, use_refit};

fn shown(pane: &ElementRef) -> Option<HtmlElement> {
    pane.get()?.dyn_into().ok()
}

fn image_paste(agent: Option<AgentDetectionInfo>) -> Option<PastedImageCapability> {
    agent.map(|agent| PastedImageCapability {
        pasted_image_native_extensions: agent.pasted_image_native_extensions,
        pasted_image_reference_template: agent.pasted_image_reference_template,
    })
}

#[component]
fn FileDrop(file_drop: Callback<(), DropTarget>) -> Element {
    let drop = use_drop_onto(file_drop.call(()));
    rsx! {
        FileDropOverlay { drop }
    }
}

#[component]
fn FindBar(session_id: String, pane: ElementRef, find: Callback<(), Rc<dyn TerminalFind>>) -> Element {
    // One for as long as the terminal is there, as the bar follows the terminal it got first.
    let terminal = use_hook(|| {
        let terminal = FoundTerminal(find.call(()));
        kangentic_ui_terminals::open::TerminalHandle::new(terminal)
    });
    rsx! {
        TerminalFindBar { terminal, session_id, pane }
    }
}

impl WorkflowsOthers for Links {
    fn agent_session(&self, sessions: &[Shared<Session>], workflow_id: &str) -> Option<Shared<Session>> {
        select_agent_session(sessions, workflow_id).cloned()
    }

    fn use_workflow_agent_working(&self, workflow_id: Option<&str>) -> bool {
        use_workflow_agent_working(workflow_id)
    }

    fn use_terminal(&self, options: TerminalOptions) -> TerminalHandle {
        let element = options.pane;
        let (pane, made_with) = use_pane(app_terminal::TerminalOptions {
            session_id: Some(options.session_id),
            font_family: Some(options.font_family),
            font_size: Some(options.font_size.get()),
            line_height: options.line_height.map(|height| height.get()),
            cursor_style: options.cursor_style.known(),
            colors: Some(options.colors),
            shell_name: options.shell_name,
            release_escape_when_pointer_outside: false,
            paste_image_capability: image_paste(options.paste_image),
            on_scrollback_settled: None,
            may_take_arrival_focus: Some(options.may_take_arrival_focus),
            link_browser: None,
        });
        let make = move || {
            let (inits, fits, flushes) = (pane.clone(), pane.clone(), pane.clone());
            let (focuses, pastes) = (pane.clone(), pane.clone());
            let element = element.clone();
            TerminalHandle {
                init: Rc::new(move || {
                    if let Some(element) = shown(&element) {
                        inits.put_into(&element);
                    }
                }),
                fit: Rc::new(move || fits.0.fit()),
                flush_resize: Rc::new(move || flushes.0.flush_resize()),
                focus: Rc::new(move || focuses.0.focus()),
                paste: Rc::new(move |text| pastes.0.paste(text)),
                find: pane.0.find(),
            }
        };
        // The page builds the terminal anew when `init` is another function.
        let mut kept = use_hook(|| CopyValue::new((made_with, make())));
        if kept.peek().0 != made_with {
            kept.set((made_with, make()));
        }
        kept.peek().1.clone()
    }

    fn use_terminal_refit(&self, refit: TerminalRefit) {
        use_refit(
            shown(&refit.pane),
            RefitOptions {
                immediate_panel_resize: refit.immediate_panel_resize,
                ..RefitOptions::default()
            },
            RefitTerminal {
                is_initialized: refit.is_initialized,
                fit: refit.fit,
                flush_resize: refit.flush_resize,
                on_deferred_resize_settled: None,
            },
        );
    }

    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        site: ArrivalFocusSite,
        pane: Option<&HtmlElement>,
    ) -> bool {
        self.app()
            .around
            .may_take_arrival_focus(Some(session_id), site, pane)
    }

    fn file_drop_overlay(&self, file_drop: TerminalFileDrop) -> Element {
        let target = move |()| DropTarget {
            session_id: Some(file_drop.session_id.clone()),
            shell_name: file_drop.shell_name.clone(),
            paste_image_capability: image_paste(file_drop.paste_image.clone()),
            focus: Rc::clone(&file_drop.focus),
            paste: Rc::clone(&file_drop.paste),
        };
        rsx! {
            FileDrop { file_drop: target }
        }
    }

    fn terminal_find_bar(&self, find: Rc<dyn TerminalFind>, session_id: &str, pane: &ElementRef) -> Element {
        rsx! {
            FindBar { session_id, pane: pane.clone(), find: move |()| Rc::clone(&find) }
        }
    }

    fn monitor_detail_content(&self, input: TaskDetailRenderInput) -> Element {
        rsx! {
            MonitorDetailContent { input }
        }
    }
}
