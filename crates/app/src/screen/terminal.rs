//! A task's terminal: the core's output on `terminal-view`, and what is typed back to the core.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use dioxus::core::Runtime;
use dioxus::prelude::*;
use kangentic_core_link::Failure;
use kangentic_shared_domain::terminal::native_terminal_defaults;
use kangentic_shared_types::TerminalCursorStyle;
use kangentic_terminal_view::draw::color::{Color, Theme};
use kangentic_terminal_view::draw::scene::CursorShape;
use kangentic_terminal_view::input::Platform;
use kangentic_terminal_view::model::CursorStyle;
use kangentic_terminal_view::web::{Event, Options, Terminal};
use kangentic_ui_helpers_board::keybindings::is_mac_platform;
use kangentic_ui_kit::link::{Joined, TerminalUpdate};
use kangentic_ui_kit::{Core, use_core};

use crate::messages::{OpenTerminalOf, TaskTerminal};

/// `TERMINAL_DEFAULT_COLORS` of `useTerminal.ts`, with the opacity at the end.
const BACKGROUND: Color = Color(0x0c0c_0cff);
const FOREGROUND: Color = Color(0xe4e4_e7ff);
const THEME: Theme = Theme {
    foreground: FOREGROUND,
    background: BACKGROUND,
    cursor: FOREGROUND,
    cursor_accent: BACKGROUND,
    selection: Color(0x3a82_f659),
    selection_inactive: None,
    selection_foreground: None,
    palette: [
        Color(0x1818_1bff),
        Color(0xc50f_1fff),
        Color(0x13a1_0eff),
        Color(0xc19c_00ff),
        Color(0x0037_daff),
        Color(0x8817_98ff),
        Color(0x3a96_ddff),
        Color(0xcccc_ccff),
        Color(0x7676_76ff),
        Color(0xe748_56ff),
        Color(0x16c6_0cff),
        Color(0xf9f1_a5ff),
        Color(0x3b78_ffff),
        Color(0xb400_9eff),
        Color(0x61d6_d6ff),
        Color(0xf2f2_f2ff),
    ],
};

/// What is open while the pane is on the page.
struct Pane {
    core: Core,
    task: String,
    parent: web_sys::Element,
    terminal: RefCell<Option<Terminal>>,
    joined: RefCell<Option<Joined>>,
    is_closed: Cell<bool>,
    /// Shows why there is no terminal, or none any more.
    refuse: Box<dyn Fn(String)>,
}

impl Pane {
    /// Joins the task's terminal. Again after the core went away, and then what was shown goes.
    async fn open(self: Rc<Self>) -> Result<(), String> {
        let ask = OpenTerminalOf {
            task_id: self.task.clone(),
        };
        let answer = self.core.request(&ask).await;
        if self.is_closed.get() {
            return Ok(());
        }
        let about = answer.map_err(|Failure { message, .. }| message)?;
        let again = self.terminal.borrow().clone();
        match again {
            Some(terminal) => terminal.reset(),
            None => {
                let terminal = self.mount(about)?;
                terminal.focus();
                *self.terminal.borrow_mut() = Some(terminal);
            }
        }
        let pane = Rc::downgrade(&self);
        let joined = self.core.join(about.terminal, move |update| {
            if let Some(pane) = pane.upgrade() {
                pane.hear(update);
            }
        });
        *self.joined.borrow_mut() = Some(joined);
        Ok(())
    }

    fn mount(self: &Rc<Self>, about: TaskTerminal) -> Result<Terminal, String> {
        let (platform, name) = platform();
        let look = native_terminal_defaults(name);
        let options = Options {
            font_family: look.font_family.to_owned(),
            font_size: look.font_size.get(),
            theme: THEME,
            cursor_style: match look.cursor_style {
                TerminalCursorStyle::Bar => CursorStyle::Bar,
                TerminalCursorStyle::Underline => CursorStyle::Underline,
                TerminalCursorStyle::Block => CursorStyle::Block,
            },
            cursor_blink: true,
            unfocused_cursor: CursorShape::None,
            ..Options::default()
        };
        let pane = Rc::downgrade(self);
        let size = (about.columns, about.rows);
        let handler = move |terminal: &Terminal, event| handle(&pane, terminal, event);
        let terminal = Terminal::mount(&self.parent, size, options, platform, 0, Box::new(handler))
            .map_err(|error| error.to_string())?;
        // It draws without WebGL too, only slower.
        if let Err(error) = terminal.use_webgl(true) {
            tracing::warn!(%error, "the terminal draws without WebGL");
        }
        Ok(terminal)
    }

    fn hear(self: &Rc<Self>, update: TerminalUpdate) {
        let Some(terminal) = self.terminal.borrow().clone() else {
            return;
        };
        match update {
            TerminalUpdate::Output(text) => {
                let pane = Rc::downgrade(self);
                let drawn = Box::new(move || {
                    if let Some(pane) = pane.upgrade()
                        && let Some(joined) = &*pane.joined.borrow()
                    {
                        joined.drawn();
                    }
                });
                if let Err(error) = terminal.write(text, Some(drawn)) {
                    tracing::error!(%error, "the terminal could not draw");
                }
            }
            // A real agent draws its whole screen again when its terminal gets a new size, and
            // `join-agents` connects the message for that. Nothing can be asked of a recording.
            TerminalUpdate::Gap => terminal.reset(),
            TerminalUpdate::Ended => {}
            TerminalUpdate::Lost => {
                let pane = self.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(error) = pane.clone().open().await {
                        (pane.refuse)(error);
                    }
                });
            }
        }
    }

    fn close(&self) {
        self.is_closed.set(true);
        self.joined.take();
        if let Some(terminal) = self.terminal.take() {
            terminal.close();
        }
    }
}

fn handle(pane: &Weak<Pane>, terminal: &Terminal, event: Event) {
    match event {
        Event::Send(text) => {
            if let Some(pane) = pane.upgrade()
                && let Some(joined) = &*pane.joined.borrow()
            {
                joined.type_text(&text);
            }
        }
        // It waits for an answer before it shows a link, and this app opens none.
        Event::Ask(ask) => terminal.answer(&ask, None),
        _ => {}
    }
}

/// `isMacPlatform` for the computer this page runs on.
pub(super) fn is_mac() -> bool {
    is_mac_platform(platform().1)
}

fn platform() -> (Platform, &'static str) {
    let agent = web_sys::window().and_then(|window| window.navigator().user_agent().ok());
    match agent {
        Some(agent) if agent.contains("Mac OS") => (Platform::Mac, "darwin"),
        Some(agent) if agent.contains("Linux") => (Platform::Linux, "linux"),
        _ => (Platform::Windows, "win32"),
    }
}

#[component]
pub fn TerminalPane(task_id: String) -> Element {
    let core = use_core();
    let shown = use_hook(|| Rc::new(RefCell::new(None::<Rc<Pane>>)));
    let refusal = use_signal(|| None::<String>);
    use_drop({
        let shown = shown.clone();
        move || {
            if let Some(pane) = shown.take() {
                pane.close();
            }
        }
    });
    let mounted = move |event: MountedEvent| {
        let Some(parent) = event.downcast::<web_sys::Element>().cloned() else {
            return;
        };
        // The core can go away at any time, so this brings the screens' runtime along.
        let runtime = Runtime::current();
        let refuse = move |why| {
            let mut refusal = refusal;
            runtime.in_scope(ScopeId::ROOT, || refusal.set(Some(why)));
        };
        let pane = Rc::new(Pane {
            core: core.clone(),
            task: task_id.clone(),
            parent,
            terminal: RefCell::default(),
            joined: RefCell::default(),
            is_closed: Cell::new(false),
            refuse: Box::new(refuse),
        });
        if let Some(before) = shown.replace(Some(pane.clone())) {
            before.close();
        }
        spawn(async move {
            if let Err(error) = pane.clone().open().await {
                (pane.refuse)(error);
            }
        });
    };
    rsx! {
        if let Some(refusal) = refusal() {
            p { class: "p-4 text-sm text-danger", "data-testid": "terminal-refusal", {refusal} }
        }
        div {
            class: "flex-1 min-h-0 overflow-auto p-2",
            "data-testid": "terminal-session-pane",
            background_color: "#0c0c0c",
            // Every key in here is the terminal's, Escape included.
            onkeydown: |event| event.stop_propagation(),
            onmounted: mounted,
        }
    }
}
