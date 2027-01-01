//! A real terminal of `terminal-view` behind [`TerminalControl`], so that the trait is known to fit one. It prints
//! made-up lines and has none of what `useTerminal` does for a session.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{OrUnknown, TerminalCursorStyle};
use kangentic_terminal_view::draw::color::{Color, Theme};
use kangentic_terminal_view::draw::scene::FindColors;
use kangentic_terminal_view::input::Platform;
use kangentic_terminal_view::web::{Event, Options, Terminal};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_terminal::open::{TerminalControl, TerminalHandle, TerminalOptions, UsedTerminal};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_text::terminal::terminal_find::{
    FindDirection, FindResults, TerminalBufferReach, TerminalFind,
};
use web_sys::HtmlElement;

use super::play::{Calls, shape_of, use_made_with};

/// The room of the scroll bar.
const SCROLLBAR: f64 = 8.0;
const LINES: usize = 120;

#[derive(Clone, Default)]
struct Heard {
    on_results: Rc<Calls<dyn Fn(FindResults)>>,
    on_buffer: Rc<Calls<dyn Fn()>>,
}

impl Heard {
    fn hear(&self, terminal: &Terminal, event: Event) {
        match event {
            Event::Found { index, count } => {
                let index = index.and_then(|index| i32::try_from(index).ok());
                let results = FindResults {
                    result_index: index.unwrap_or(-1),
                    result_count: u32::try_from(count).unwrap_or(u32::MAX),
                };
                self.on_results.now().iter().for_each(|call| call(results));
            }
            Event::ScreenChanged => self.on_buffer.now().iter().for_each(|call| call()),
            Event::Ask(ask) => terminal.answer(&ask, None),
            // Prints what is typed, as a shell would.
            Event::Send(text) => {
                // Fails only when too much text waits already.
                let _ = terminal.write(text.replace('\r', "\r\n"), None);
            }
            _ => {}
        }
    }
}

struct Real {
    screens: Screens,
    latest: Rc<RefCell<TerminalOptions>>,
    pane: RefCell<Option<HtmlElement>>,
    shown: Rc<RefCell<Option<Terminal>>>,
    is_pending: Rc<Cell<bool>>,
    heard: Heard,
}

fn looks(options: &TerminalOptions) -> Options {
    let color = |text: &Option<String>| text.as_deref().and_then(Color::parse);
    let mut theme = Theme {
        background: Color(0x0C0C_0CFF),
        foreground: Color(0xE4E4_E7FF),
        ..Theme::default()
    };
    theme.background = color(&options.colors.background).unwrap_or(theme.background);
    theme.foreground = color(&options.colors.foreground).unwrap_or(theme.foreground);
    theme.cursor = color(&options.colors.cursor).unwrap_or(theme.foreground);
    theme.cursor_accent = theme.background;
    Options {
        font_family: options.font_family.clone(),
        font_size: options.font_size.get(),
        line_height: options.line_height.map_or(1.0, |height| height.get()),
        theme,
        cursor_style: match options.cursor_style {
            OrUnknown::Known(style) => style,
            OrUnknown::Unknown(_) => TerminalCursorStyle::Block,
        },
        scrollback: 5000,
        find_colors: Some(FindColors {
            found: Color(0x5A4F_1DFF),
            current: Color(0x8C7A_2BFF),
            current_edge: Color(0xD9B8_3FFF),
        }),
        ..Options::default()
    }
}

/// How many cells of this size fit into a length.
fn cells(length: f64, cell: f64) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a page is never that wide, and a length below nothing gives one cell"
    )]
    let count = (length / cell).floor().max(1.0) as usize;
    count
}

fn fit(terminal: &Terminal, pane: &HtmlElement) {
    if let Some((width, height)) = terminal.cell_size() {
        let room = pane.get_bounding_client_rect();
        terminal.resize(
            cells(room.width() - SCROLLBAR, width),
            cells(room.height(), height),
        );
    }
}

fn printed() -> String {
    let line = |number: usize| {
        format!(
            "\x1b[3{}mline\x1b[0m {number} of the run\r\n",
            number % 7 + 1
        )
    };
    (1..=LINES).map(line).collect()
}

impl TerminalControl for Real {
    fn init(&self, pane: &HtmlElement) {
        if let Some(before) = self.shown.take() {
            before.close();
        }
        let heard = self.heard.clone();
        let terminal = Terminal::mount(
            pane,
            (80, 24),
            looks(&self.latest.borrow()),
            Platform::Windows,
            1,
            Box::new(move |terminal, event| heard.hear(terminal, event)),
        );
        let terminal = match terminal {
            Ok(terminal) => terminal,
            Err(error) => {
                tracing::error!(%error, "no terminal");
                return;
            }
        };
        fit(&terminal, pane);
        self.is_pending.set(true);
        let (is_pending, latest, screens) = (
            Rc::clone(&self.is_pending),
            Rc::clone(&self.latest),
            self.screens.clone(),
        );
        let done = move || {
            is_pending.set(false);
            let on_settled = latest.borrow().on_scrollback_settled;
            if let Some(on_settled) = on_settled {
                let _screens = screens.enter();
                on_settled.call(());
            }
        };
        // Fails only when too much text waits already.
        let _ = terminal.write(printed(), Some(Box::new(done)));
        self.shown.replace(Some(terminal));
        self.pane.replace(Some(pane.clone()));
    }

    fn fit(&self) {
        if let (Some(terminal), Some(pane)) = (&*self.shown.borrow(), &*self.pane.borrow()) {
            fit(terminal, pane);
        }
    }

    fn flush_resize(&self) {}

    fn focus(&self) {
        if let Some(terminal) = &*self.shown.borrow() {
            terminal.focus();
        }
    }

    fn paste(&self, text: &str) -> bool {
        let shown = self.shown.borrow();
        if let Some(terminal) = &*shown {
            terminal.paste(text);
        }
        shown.is_some()
    }

    fn reload_scrollback(&self, _: bool) {
        if let Some(terminal) = &*self.shown.borrow() {
            terminal.reset();
            // Fails only when too much text waits already.
            let _ = terminal.write(printed(), None);
        }
    }

    fn is_scrollback_pending(&self) -> bool {
        self.is_pending.get()
    }

    fn suppress_data(&self, _: bool) {}

    fn find(&self) -> Rc<dyn TerminalFind> {
        Rc::new(RealFind {
            shown: Rc::clone(&self.shown),
            heard: self.heard.clone(),
        })
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        if let Some(terminal) = self.shown.take() {
            terminal.close();
        }
    }
}

struct RealFind {
    shown: Rc<RefCell<Option<Terminal>>>,
    heard: Heard,
}

impl RealFind {
    /// The terminal, with nothing borrowed: it tells its find results at once.
    fn terminal(&self) -> Option<Terminal> {
        self.shown.borrow().clone()
    }
}

impl TerminalFind for RealFind {
    fn find(&self, query: &str, direction: FindDirection) {
        if let Some(terminal) = self.terminal() {
            terminal.find(query, matches!(direction, FindDirection::Older));
        }
    }

    fn clear(&self) {
        if let Some(terminal) = self.terminal() {
            terminal.close_find();
            terminal.clear_selection();
        }
    }

    fn focus_terminal(&self) {
        if let Some(terminal) = self.terminal() {
            terminal.focus();
        }
    }

    fn read_reach(&self) -> TerminalBufferReach {
        self.terminal()
            .map_or_else(TerminalBufferReach::default, |terminal| {
                terminal.read(|content| {
                    let line = |line: i32| usize::try_from(line).unwrap_or(0);
                    let buffer = content.buffer();
                    TerminalBufferReach::new(
                        content.is_alternate(),
                        line(buffer.base),
                        line(buffer.y),
                    )
                })
            })
    }

    fn open_history(&self) -> LocalBoxFuture<'static, bool> {
        Box::pin(async { false })
    }

    fn close_history(&self) {}

    fn on_results(&self, listener: Box<dyn Fn(FindResults)>) -> Registration {
        Registration::new(self.heard.on_results.add(Rc::from(listener)))
    }

    fn on_buffer_change(&self, listener: Box<dyn Fn()>) -> Registration {
        Registration::new(self.heard.on_buffer.add(Rc::from(listener)))
    }
}

/// `useTerminal`, as far as a page with no session needs it.
pub fn use_real_terminal(options: TerminalOptions) -> UsedTerminal {
    let made_with = use_made_with(shape_of(&options));
    let latest = use_hook(|| Rc::new(RefCell::new(options.clone())));
    latest.replace(options);
    let terminal = use_hook(|| {
        TerminalHandle::new(Real {
            screens: Screens::here(),
            latest,
            pane: RefCell::default(),
            shown: Rc::default(),
            is_pending: Rc::default(),
            heard: Heard::default(),
        })
    });
    UsedTerminal {
        terminal,
        made_with,
    }
}
