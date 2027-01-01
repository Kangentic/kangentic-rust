//! What the terminals and the monitor take from the other screens.
//!
//! The task window's terminals and those of the Command Terminal are drawn by two crates, and both use the one
//! terminal of `ui-app`: a [`Pane`].

use std::rc::Rc;

use dioxus::core::use_drop;
use dioxus::prelude::*;
use kangentic_shared_types::{AgentDetectionInfo, MonitorRowTrack, Number, PastedImageCapability};
use kangentic_ui_app::hooks::use_terminal::{self as app_terminal, ReloadOptions, use_terminal};
use kangentic_ui_app::hooks::use_terminal_file_drop::{DropTarget, use_terminal_file_drop};
use kangentic_ui_app::hooks::use_terminal_refit::{
    RefitOptions, RefitTerminal, use_terminal_refit,
};
use kangentic_ui_app::hooks::use_value_pulse::{PulseLook, ValuePulse};
use kangentic_ui_app::use_frame;
use kangentic_ui_command_bar::elsewhere as command;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_hooks::terminal::use_deferred_terminal_init::{
    TerminalInitCallbacks, use_deferred_terminal_init,
};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_terminal::file_drop_overlay::FileDropOverlay;
use kangentic_ui_terminal::open::{
    FileDrop, TerminalControl, TerminalHandle, TerminalOptions, TerminalRefit, TerminalsOthers,
    UsedTerminal,
};
use kangentic_ui_terminal::terminal_find_bar::TerminalFindBar;
use kangentic_ui_terminal::terminal_look::{
    use_may_focus_on_arrival, use_pane_element, use_terminal_look,
};
use kangentic_ui_terminal::terminals_page::use_terminals_page;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::terminal::terminal_find::TerminalFind;
use kangentic_ui_workflows::progress::workflow_strip::{
    ProjectStripLabel, WorkflowStepTrack, WorkflowStripLabel,
};
use web_sys::HtmlElement;

use crate::screen::app::Links;

/// The terminal of one component, for whichever crate drew the component.
#[derive(Clone)]
pub struct Pane(pub app_terminal::TerminalHandle);

impl Pane {
    pub fn put_into(&self, pane: &HtmlElement) {
        self.0.element.set(Some(pane.clone().into()));
        self.0.init_terminal();
    }
}

impl TerminalControl for Pane {
    fn init(&self, pane: &HtmlElement) {
        self.put_into(pane);
    }

    fn fit(&self) {
        self.0.fit();
    }

    fn flush_resize(&self) {
        self.0.flush_resize();
    }

    fn focus(&self) {
        self.0.focus();
    }

    fn paste(&self, text: &str) -> bool {
        self.0.paste(text)
    }

    fn reload_scrollback(&self, skip_resize: bool) {
        self.0.reload_scrollback(if skip_resize {
            ReloadOptions::KEEP_SIZE
        } else {
            ReloadOptions::default()
        });
    }

    fn is_scrollback_pending(&self) -> bool {
        self.0.is_scrollback_pending()
    }

    fn suppress_data(&self, suppress: bool) {
        self.0.set_suppressed(suppress);
    }

    fn find(&self) -> Rc<dyn TerminalFind> {
        self.0.find()
    }
}

impl command::PaneTerminal for Pane {
    fn init(&self, pane: &HtmlElement) {
        self.put_into(pane);
    }

    fn fit(&self) {
        self.0.fit();
    }

    fn flush_resize(&self) {
        self.0.flush_resize();
    }

    fn focus(&self) {
        self.0.focus();
    }

    fn paste(&self, text: &str) -> bool {
        self.0.paste(text)
    }

    fn grid(&self) -> Option<(Number, Number)> {
        let grid = self.0.dimensions()?;
        Some((grid.cols.into(), grid.rows.into()))
    }

    fn reload_scrollback(&self) {
        self.0.reload_scrollback(ReloadOptions::default());
    }

    fn suppress_data(&self, suppress: bool) {
        self.0.set_suppressed(suppress);
    }

    fn find(&self) -> Rc<dyn TerminalFind> {
        self.0.find()
    }
}

/// A terminal of the Command Terminal, for the find bar of `ui-terminal`.
pub struct PaneOfCommandTerminal(pub command::TerminalHandle);

impl TerminalControl for PaneOfCommandTerminal {
    fn init(&self, pane: &HtmlElement) {
        self.0.init(pane);
    }

    fn fit(&self) {
        self.0.fit();
    }

    fn flush_resize(&self) {
        self.0.flush_resize();
    }

    fn focus(&self) {
        self.0.focus();
    }

    fn paste(&self, text: &str) -> bool {
        self.0.paste(text)
    }

    fn reload_scrollback(&self, _: bool) {
        self.0.reload_scrollback();
    }

    // Only the pane itself asks this, and it has the other handle.
    fn is_scrollback_pending(&self) -> bool {
        false
    }

    fn suppress_data(&self, suppress: bool) {
        self.0.suppress_data(suppress);
    }

    fn find(&self) -> Rc<dyn TerminalFind> {
        self.0.find()
    }
}

/// A terminal the find bar of `ui-terminal` only searches, for a screen that has all its other parts.
pub struct FoundTerminal(pub Rc<dyn TerminalFind>);

impl TerminalControl for FoundTerminal {
    fn init(&self, _: &HtmlElement) {}

    fn fit(&self) {}

    fn flush_resize(&self) {}

    fn focus(&self) {}

    fn paste(&self, _: &str) -> bool {
        false
    }

    fn reload_scrollback(&self, _: bool) {}

    fn is_scrollback_pending(&self) -> bool {
        false
    }

    fn suppress_data(&self, _: bool) {}

    fn find(&self) -> Rc<dyn TerminalFind> {
        Rc::clone(&self.0)
    }
}

/// The terminal and a number that goes up when what it is made with changes.
pub fn use_pane(options: app_terminal::TerminalOptions) -> (Pane, u64) {
    let look = (
        (options.session_id.clone(), options.font_family.clone()),
        (options.font_size, options.line_height, options.cursor_style),
        (options.colors.clone(), options.shell_name.clone()),
        options.release_escape_when_pointer_outside,
    );
    let mut made_with = use_hook(|| CopyValue::new((0_u64, look.clone())));
    if made_with.peek().1 != look {
        let next = made_with.peek().0 + 1;
        made_with.set((next, look));
    }
    (Pane(use_terminal(options)), made_with.peek().0)
}

fn number(number: Number) -> f64 {
    number.get()
}

/// `callback` for a terminal, which can go on for a moment after the component that drew it: what it printed so far is
/// still on its way. A call that comes then does nothing, as in the original, and here the callback is gone.
fn use_called(callback: Option<Callback<()>>) -> Option<Rc<dyn Fn()>> {
    let life = use_hook(Life::default);
    use_drop({
        let life = life.clone();
        move || drop(life.end_on_drop())
    });
    callback.map(|callback| {
        Rc::new(move || {
            if !life.is_over() {
                callback.call(());
            }
        }) as Rc<dyn Fn()>
    })
}

/// How an agent takes a pasted picture.
pub fn image_paste(agent: Option<&AgentDetectionInfo>) -> Option<PastedImageCapability> {
    agent.map(|agent| PastedImageCapability {
        pasted_image_native_extensions: agent.pasted_image_native_extensions.clone(),
        pasted_image_reference_template: agent.pasted_image_reference_template.clone(),
    })
}

pub fn use_drop_onto(target: DropTarget) -> FileDrop {
    let drop = use_terminal_file_drop(target);
    FileDrop {
        file_drag_active: drop.file_drag_active,
        hovering_overlay: drop.hovering_overlay,
        handle_overlay_drag_enter: drop.ondragenter,
        handle_overlay_drag_leave: drop.ondragleave,
        handle_overlay_drag_over: drop.ondragover,
        handle_overlay_drop: drop.ondrop,
    }
}

/// `useValuePulse`, for an element of the caller's.
pub fn use_pulse<T: Clone + PartialEq + 'static>(value: T, reset_key: String) -> ElementRef {
    let frame = use_frame();
    let element = use_hook(ElementRef::default);
    let pulse = use_hook(|| Rc::new(ValuePulse::<T, String, web_sys::Element>::default()));
    use_effect_on((value, reset_key), {
        let (element, pulse) = (element.clone(), Rc::clone(&pulse));
        move |(value, reset_key)| {
            pulse.set_element(element.get());
            pulse.show(
                &frame,
                value.clone(),
                reset_key.clone(),
                PulseLook::default(),
            );
        }
    });
    use_drop(move || pulse.end());
    element
}

/// `useTerminal`, `useTerminalRefit` and `useTerminalFileDrop` for the Command Terminal.
pub fn use_command_pane(options: command::TerminalOptions) -> command::UsedTerminal {
    let (pane, made_with) = use_pane(app_terminal::TerminalOptions {
        session_id: Some(options.session_id),
        font_family: Some(options.font_family),
        font_size: Some(number(options.font_size)),
        line_height: options.line_height.map(number),
        cursor_style: options.cursor_style.known(),
        colors: Some(options.colors),
        shell_name: options.shell_name,
        release_escape_when_pointer_outside: false,
        paste_image_capability: options.paste_image_capability,
        on_scrollback_settled: None,
        may_take_arrival_focus: Some(options.may_take_arrival_focus),
        link_browser: options.link_browser,
    });
    command::UsedTerminal {
        terminal: use_hook(|| command::TerminalHandle::new(pane)),
        made_with,
    }
}

pub fn use_command_refit(refit: command::TerminalRefit) {
    let (fit, flush) = (refit.terminal.clone(), refit.terminal);
    use_terminal_refit(
        refit.pane,
        RefitOptions {
            immediate_panel_resize: true,
            ..RefitOptions::default()
        },
        RefitTerminal {
            is_initialized: refit.is_initialized,
            fit: Rc::new(move || fit.fit()),
            flush_resize: Rc::new(move || flush.flush_resize()),
            on_deferred_resize_settled: None,
        },
    );
}

pub fn use_command_file_drop(
    session_id: &str,
    terminal: &command::TerminalHandle,
    shell_name: Option<String>,
    paste_image_capability: Option<PastedImageCapability>,
) -> FileDrop {
    let (focus, paste) = (terminal.clone(), terminal.clone());
    use_drop_onto(DropTarget {
        session_id: Some(session_id.to_owned()),
        shell_name,
        paste_image_capability,
        focus: Rc::new(move || focus.focus()),
        paste: Rc::new(move |text| paste.paste(text)),
    })
}

impl TerminalsOthers for Links {
    fn use_value_pulse(&self, value: Option<String>, reset_key: &str) -> ElementRef {
        use_pulse(value, reset_key.to_owned())
    }

    fn project_strip_label(&self, name: &str, test_id: &'static str) -> Element {
        rsx! {
            ProjectStripLabel { name, test_id }
        }
    }

    fn workflow_strip_label(
        &self,
        icon: Element,
        label: &str,
        class: &'static str,
        test_id: &'static str,
    ) -> Element {
        rsx! {
            WorkflowStripLabel { icon, label, class, test_id }
        }
    }

    fn workflow_step_track(&self, track: &MonitorRowTrack) -> Element {
        rsx! {
            WorkflowStepTrack {
                steps: Rc::new(track.steps.clone()),
                ends: track.ends.clone().map(Rc::new),
                place: track.place,
            }
        }
    }

    fn use_terminal(&self, options: TerminalOptions) -> UsedTerminal {
        let on_scrollback_settled = use_called(options.on_scrollback_settled);
        let (pane, made_with) = use_pane(app_terminal::TerminalOptions {
            session_id: Some(options.session_id),
            font_family: Some(options.font_family),
            font_size: Some(number(options.font_size)),
            line_height: options.line_height.map(number),
            cursor_style: options.cursor_style.known(),
            colors: Some(options.colors),
            shell_name: options.shell_name,
            release_escape_when_pointer_outside: options.release_escape_when_pointer_outside,
            paste_image_capability: options.paste_image_capability,
            on_scrollback_settled,
            may_take_arrival_focus: Some(options.may_take_arrival_focus),
            link_browser: options.link_browser,
        });
        UsedTerminal {
            terminal: use_hook(|| TerminalHandle::new(pane)),
            made_with,
        }
    }

    fn use_terminal_refit(&self, refit: TerminalRefit) {
        let on_deferred_resize_settled = use_called(refit.on_deferred_resize_settled);
        let (fit, flush) = (refit.terminal.clone(), refit.terminal);
        use_terminal_refit(
            refit.pane,
            RefitOptions {
                enabled: refit.enabled,
                defer_container_resize: refit.defer_container_resize,
                immediate_panel_resize: refit.immediate_panel_resize,
            },
            RefitTerminal {
                is_initialized: refit.is_initialized,
                fit: Rc::new(move || fit.fit()),
                flush_resize: Rc::new(move || flush.flush_resize()),
                on_deferred_resize_settled,
            },
        );
    }

    fn use_terminal_file_drop(
        &self,
        session_id: &str,
        terminal: &TerminalHandle,
        shell_name: Option<String>,
        paste_image_capability: Option<PastedImageCapability>,
    ) -> FileDrop {
        let (focus, paste) = (terminal.clone(), terminal.clone());
        use_drop_onto(DropTarget {
            session_id: Some(session_id.to_owned()),
            shell_name,
            paste_image_capability,
            focus: Rc::new(move || focus.focus()),
            paste: Rc::new(move |text| paste.paste(text)),
        })
    }

    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        site: ArrivalFocusSite,
        element: Option<&HtmlElement>,
    ) -> bool {
        self.app()
            .around
            .may_take_arrival_focus(Some(session_id), site, element)
    }
}

/// The terminal of the agent in the Artifacts view, `ArtifactAgentTerminal` in `ArtifactAgentBar.tsx`.
#[component]
pub fn DrawerTerminal(
    session_id: String,
    /// The session's shell, empty before the session is known.
    shell: String,
    paste_image_capability: Option<PastedImageCapability>,
) -> Element {
    let page = use_terminals_page();
    let others = Rc::clone(page.terminals());
    let look = use_terminal_look();
    let shell_name = (!shell.is_empty()).then_some(shell);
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
        paste_image_capability: paste_image_capability.clone(),
        on_scrollback_settled: None,
        may_take_arrival_focus: Rc::clone(&may_focus),
        link_browser: None,
    });
    let drop =
        others.use_terminal_file_drop(&session_id, &terminal, shell_name, paste_image_capability);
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
    let element = pane.element.clone();
    rsx! {
        FileDropOverlay { drop }
        div {
            onmounted: move |event| pane.keep(&event),
            class: "h-full",
            "data-testid": "artifact-agent-terminal",
        }
        TerminalFindBar { terminal, session_id, pane: element }
    }
}
