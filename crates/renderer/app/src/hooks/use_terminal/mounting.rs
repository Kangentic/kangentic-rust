//! How a pane's terminal comes and goes, and what the user does in it: keys, clicks on links, and the page's
//! menu.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use crate::hooks::use_terminal::terminal_link_handler::TerminalLinkHandler;
use crate::hooks::use_terminal::terminal_repaint_wait::TerminalRepaintWait;
use crate::hooks::use_terminal::write_batcher::WriteBatcher;
use kangentic_shared_domain::js;
use kangentic_shared_domain::pty::{RoundTripInput, is_single_keystroke, is_single_mouse_report};
use kangentic_shared_types::Number;
use kangentic_ui_hooks::input::use_keybinding::{Handler, KeybindingOptions};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_text::terminal::scroll_latency_probe::NotedStage;
use kangentic_ui_utils_text::terminal::terminal_clipboard::{
    ClipboardTerminal, KeyAnswer, PasteFiles, TerminalClipboard, TerminalKeyEvent,
    copy_selection_to_clipboard,
};
use kangentic_ui_utils_text::terminal::terminal_font::AppliedTerminalFont;
use kangentic_ui_utils_text::terminal::terminal_links::link_gesture::{
    TerminalLinkGesture, held_press_after_report, is_button_report,
};
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::{
    TerminalLinkTargets, read_link_click_target,
};
use kangentic_ui_utils_text::terminal::terminal_links::register_terminal_links::link_opens_on;
use kangentic_ui_utils_text::terminal::terminal_webgl::{
    AttachWebglOptions, DEFAULT_RETRY_DELAYS_MS, WEBGL_ATTACH_BUDGET,
};
use kangentic_window_api::messages::sessions::ResetTerminal;
use kangentic_window_api::messages::shell::OpenExternal;
use serde_json::json;

use super::TerminalPane;
use super::page_terminal::{PageTerminal, TerminalLook};
use super::replay::ReloadOptions;

/// How a terminal's links open.
#[derive(Clone)]
pub struct PaneLinks {
    pub gesture: Rc<TerminalLinkGesture>,
    pub targets: Rc<TerminalLinkTargets>,
    /// The links a program gave an address itself.
    pub program: Rc<TerminalLinkHandler>,
}

/// What a terminal is made with.
pub struct OpenTerminal {
    /// Who hears what happens in it.
    pub pane: Weak<TerminalPane>,
    pub look: TerminalLook,
    pub links: PaneLinks,
    pub session_id: Option<String>,
}

/// What the page's menu does in the terminal under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageMenu {
    Copy,
    SelectAll,
    Paste,
}

impl PageMenu {
    pub const ALL: [Self; 3] = [Self::Copy, Self::SelectAll, Self::Paste];

    /// The page's event for it.
    #[must_use]
    pub const fn event(self) -> &'static str {
        match self {
            Self::Copy => "terminal-copy",
            Self::SelectAll => "terminal-select-all",
            Self::Paste => "terminal-paste",
        }
    }
}

/// A pane's terminal, and what goes with it.
pub(super) struct Mounted {
    pub(super) terminal: Rc<dyn PageTerminal>,
    /// The session it was made for.
    pub(super) session_id: Option<String>,
    pub(super) renderer_key: String,
    typed: Rc<WriteBatcher>,
    clipboard: TerminalClipboard,
    links: PaneLinks,
    /// The report of a press on a link, kept until it is known whether the press is a click.
    held_press: RefCell<Option<String>>,
    /// The graphics card, the page's lists, and the main process's list, which end in this order.
    leaves: RefCell<Option<[Registration; 3]>>,
}

impl TerminalPane {
    fn new_links(self: &Rc<Self>) -> PaneLinks {
        let is_mac = self.page.platform == "darwin";
        let (pane, frame, configs) = (
            Rc::downgrade(self),
            self.frame.clone(),
            self.frame.configs.clone(),
        );
        let targets = Rc::new(TerminalLinkTargets {
            get_browser: Box::new(move || {
                let pane = pane.upgrade()?;
                let options = pane.options.borrow();
                options.link_browser.clone()
            }),
            open_external: Box::new(move |url| {
                frame.ask_unhandled(OpenExternal {
                    url: url.to_owned(),
                })
            }),
            read_click_target: Box::new(move || {
                read_link_click_target(configs.get().config.link_click_target.as_ref())
            }),
            is_mac,
        });
        let opens_on = link_opens_on(Rc::clone(&targets));
        let gesture =
            TerminalLinkGesture::new(Rc::clone(&self.frame.timers), is_mac, Some(opens_on));
        let program = Rc::new(TerminalLinkHandler {
            targets: Rc::clone(&targets),
            gesture: Some(Rc::clone(&gesture)),
        });
        PaneLinks {
            gesture,
            targets,
            program,
        }
    }

    /// Collects what is typed in one go, and gives it to the session.
    fn new_batcher(&self, session_id: Option<String>) -> Rc<WriteBatcher> {
        let page = self.page.clone();
        WriteBatcher::new(Rc::clone(&self.page.microtasks), move |typed| {
            let Some(session_id) = &session_id else {
                return;
            };
            let input = if is_single_keystroke(&typed) {
                Some(RoundTripInput::Key)
            } else if is_single_mouse_report(&typed) {
                Some(RoundTripInput::Mouse)
            } else {
                None
            };
            if input.is_some() {
                let length = Some(js::length(&typed));
                page.probe
                    .note_stage(session_id, NotedStage::Send, length, input);
            }
            page.line.write(session_id, &typed);
        })
    }

    fn new_clipboard(
        self: &Rc<Self>,
        terminal: &Rc<dyn PageTerminal>,
        typed: &Rc<WriteBatcher>,
        session_id: Option<String>,
    ) -> TerminalClipboard {
        let (pane, typed, over) = (Rc::downgrade(self), Rc::clone(typed), Rc::clone(terminal));
        let options = self.options.borrow();
        TerminalClipboard {
            terminal: Rc::clone(terminal) as Rc<dyn ClipboardTerminal>,
            clipboard: Rc::clone(&self.page.clipboard),
            files: PasteFiles {
                host: Rc::new(self.frame.clone()),
                toasts: Rc::new(self.frame.clone()),
                failure_fields: ipc_failure_toast_fields,
                platform: self.page.platform.clone(),
            },
            interrupts: Rc::clone(&self.page.interrupts),
            spawn: Rc::clone(&self.page.spawn),
            on_write: Some(Box::new(move |text| typed.schedule(text))),
            shell_name: options.shell_name.clone(),
            session_id,
            releases_escape: options
                .release_escape_when_pointer_outside
                .then(|| Box::new(move || over.is_pointer_over()) as Box<dyn Fn() -> bool>),
            // The newest one, unlike the shell, which stays the one the terminal was made with.
            pasted_image_capability: Rc::new(move || {
                let pane = pane.upgrade()?;
                let options = pane.options.borrow();
                options.paste_image_capability.clone()
            }),
        }
    }

    fn attach_webgl(self: &Rc<Self>, terminal: &Rc<dyn PageTerminal>, key: &str) -> Registration {
        let (draws, pane) = (Rc::clone(terminal), Rc::downgrade(self));
        let options = AttachWebglOptions {
            create_addon: Box::new(move |on_lost| draws.draw_with_webgl(on_lost)),
            retry_delays_ms: DEFAULT_RETRY_DELAYS_MS.to_vec(),
            attach_budget: WEBGL_ATTACH_BUDGET,
            on_renderer_change: Some(Box::new(move |_| {
                if let Some(pane) = pane.upgrade() {
                    pane.renderer_changed();
                }
            })),
        };
        self.page.webgl.attach(key, options)
    }

    /// Makes the pane's terminal. `open` puts it on the page, or says that it cannot. A pane that has one keeps
    /// it.
    pub fn init(self: &Rc<Self>, open: impl FnOnce(OpenTerminal) -> Option<Rc<dyn PageTerminal>>) {
        if self.mounted.borrow().is_some() {
            return;
        }
        let timers = Rc::clone(&self.frame.timers);
        let started_at = timers.now();
        let session_id = self.session_id();
        let look = self.configured_look();
        self.applied_font.replace(Some(AppliedTerminalFont {
            family: look.font_family.clone(),
            size: look.font_size,
        }));
        self.keep_background(&look);
        let links = self.new_links();
        let opened = open(OpenTerminal {
            pane: Rc::downgrade(self),
            look,
            links: links.clone(),
            session_id: session_id.clone(),
        });
        let Some(terminal) = opened else {
            return;
        };
        self.new_search(&*terminal);
        let made_at = timers.now();
        let typed = self.new_batcher(session_id.clone());
        let clipboard = self.new_clipboard(&terminal, &typed, session_id.clone());
        let renderer_key = session_id.clone().unwrap_or_else(|| {
            let number = self.page.transient_terminals.get() + 1;
            self.page.transient_terminals.set(number);
            format!("transient-{number}")
        });
        let webgl_started_at = timers.now();
        let webgl = self.attach_webgl(&terminal, &renderer_key);
        let webgl_ended_at = timers.now();
        if session_id.is_some() {
            let trace = Rc::clone(&self.page.trace);
            let wait = TerminalRepaintWait::new(Rc::clone(&timers), trace);
            self.repaint_wait.replace(Some(wait));
        }
        let listed = terminal.register(session_id.as_deref());
        let known = self.page.mounted.register(session_id.as_deref());
        let mounted = Rc::new(Mounted {
            terminal: Rc::clone(&terminal),
            session_id: session_id.clone(),
            renderer_key,
            typed,
            clipboard,
            links,
            held_press: RefCell::default(),
            leaves: RefCell::new(Some([webgl, listed, known])),
        });
        self.mounted.replace(Some(Rc::clone(&mounted)));
        let (branch, fitting) = if let Some(session_id) = &session_id {
            let released = Rc::downgrade(&mounted);
            // The press was the start of a drag, so the program gets it after all.
            mounted.links.gesture.on_claim_released(move || {
                if let Some(mounted) = released.upgrade()
                    && let Some(held) = mounted.held_press.take()
                {
                    mounted.typed.schedule(&held);
                }
            });
            ("session", self.replay_on_mount(&*terminal, session_id))
        } else {
            // Whether it fits is nothing to act on here, as in the original.
            let (_, fitting) = self.first_fit(&*terminal);
            ("session-less", fitting)
        };
        self.trace("init-timing", || {
            let ended_at = timers.now();
            let rounded = |milliseconds: f64| Number::new((milliseconds * 10.0).round() / 10.0);
            let (making, webgl) = (made_at - started_at, webgl_ended_at - webgl_started_at);
            json!({
                "branch": branch,
                "constructMs": rounded(making),
                "webglMs": rounded(webgl),
                "fitMs": rounded(fitting),
                "reusableMs": rounded(making + webgl),
                "syncTotalMs": rounded(ended_at - started_at),
                "startedAtMs": rounded(started_at),
                "endedAtMs": rounded(ended_at),
            })
        });
    }

    /// The pane goes away, and its terminal with it.
    pub fn unmount(&self) {
        self.following.end();
        drop(self.resize_timer.take());
        self.replay.clear_watchdog();
        let mounted = self.mounted.borrow().clone();
        if let Some(mounted) = &mounted {
            mounted.typed.flush();
        }
        let session_id = self.session_id();
        self.leave_find(session_id.clone());
        if let Some(session_id) = &session_id {
            let place = mounted.as_ref().filter(|_| !self.is_at_bottom.get());
            let place = place.map(|mounted| self.place_to_save(mounted.terminal.place()));
            self.page.saved_places.save(session_id, place);
        }
        if let Some(wait) = self.repaint_wait.take() {
            wait.dispose();
        }
        self.hold.forget();
        if let Some(mounted) = &mounted {
            let leaves = mounted.leaves.take();
            // An array drops its first one first.
            drop(leaves);
        }
        self.applied_font.take();
        self.grid.forget();
        if let Some(mounted) = &mounted {
            mounted.terminal.close();
        }
        self.mounted.take();
        self.forget_search();
        self.looks.end();
    }

    /// The terminal has something for the program: what was typed, or a report of the mouse.
    pub fn typed(&self, data: &str) {
        let mounted = self.mounted.borrow().clone();
        let Some(mounted) = mounted else {
            return;
        };
        let Some(session_id) = &mounted.session_id else {
            return;
        };
        if is_button_report(data) {
            let held = mounted.held_press.take();
            if mounted.links.gesture.is_clicking_link() {
                let held = held_press_after_report(data, held.as_deref()).map(str::to_owned);
                mounted.held_press.replace(held);
                return;
            }
        }
        mounted.typed.schedule(data);
        if is_single_mouse_report(data) {
            let length = Some(js::length(data));
            self.page
                .probe
                .note_stage(session_id, NotedStage::Report, length, None);
        }
    }

    /// The view moved over the content, or the content under it.
    pub fn scrolled(&self) {
        if let Some(terminal) = self.terminal() {
            let place = terminal.place();
            self.is_at_bottom.set(place.is_at_bottom());
            // What is marked would be gone with the old lines.
            if place.is_near_oldest() && !terminal.has_selection() {
                self.load_the_rest();
            }
        }
    }

    /// A key, before the terminal takes it.
    #[must_use]
    pub fn key_pressed(&self, key: &TerminalKeyEvent) -> KeyAnswer {
        let mounted = self.mounted.borrow().clone();
        mounted.map_or(
            KeyAnswer {
                to_terminal: true,
                stop_propagation: false,
            },
            |mounted| mounted.clipboard.key_pressed(key),
        )
    }

    /// A program copies something: what followed `OSC 52 ;`.
    pub fn copied_by_program(&self, data: &str) {
        let mounted = self.mounted.borrow().clone();
        if let Some(mounted) = mounted {
            mounted.clipboard.copy_from_program(data);
        }
    }

    /// The page's menu was used at this place in the window.
    pub fn menu_used(self: &Rc<Self>, menu: PageMenu, place: Option<(f64, f64)>) {
        let (Some(terminal), Some((x, y))) = (self.terminal(), place) else {
            return;
        };
        let pane = terminal.pane_rect();
        if x < pane.left || x > pane.right || y < pane.top || y > pane.bottom {
            return;
        }
        match menu {
            PageMenu::Copy => {
                let terminal: Rc<dyn ClipboardTerminal> = terminal;
                copy_selection_to_clipboard(&*terminal, &*self.page.clipboard);
            }
            PageMenu::SelectAll => terminal.select_all(),
            PageMenu::Paste => {
                let (pane, text) = (Rc::clone(self), self.page.clipboard.read_text());
                drop(self.start(async move {
                    if let Some(text) = text.await.filter(|text| !text.is_empty()) {
                        pane.paste(&text);
                    }
                }));
            }
        }
    }

    /// Whether the terminal has the keyboard.
    #[must_use]
    pub fn has_focus(&self) -> bool {
        self.terminal().is_some_and(|terminal| terminal.has_focus())
    }

    /// What the `terminal.reset` shortcut does, and how it listens.
    #[must_use]
    pub fn reset_shortcut(self: &Rc<Self>) -> (Handler, KeybindingOptions) {
        let (pane, asked) = (Rc::downgrade(self), Rc::downgrade(self));
        let handler: Handler = Rc::new(move |event| {
            if let Some(pane) = pane.upgrade().filter(|_| !event.is_repeat()) {
                pane.reset();
            }
        });
        let options = KeybindingOptions {
            capture: true,
            enabled: self.session_id().is_some(),
            when: Some(Rc::new(move |_| {
                asked.upgrade().is_some_and(|pane| pane.has_focus())
            })),
            ..KeybindingOptions::default()
        };
        (handler, options)
    }

    /// Resets the program's terminal, and writes this one anew.
    fn reset(self: &Rc<Self>) {
        let Some(session_id) = self.session_id() else {
            return;
        };
        let (pane, reset) = (
            Rc::clone(self),
            self.frame.ask(ResetTerminal { session_id }),
        );
        drop(self.start(async move {
            if reset.await.is_ok() {
                pane.reload_scrollback(ReloadOptions::QUIET);
            }
        }));
    }
}
