//! What the find bar does in a pane's terminal, and an agent's whole conversation, which the agent writes out
//! for the time of a search.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_types::HistoryViewOpenResult;
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_text::terminal::terminal_find::{
    FindDirection, FindResults, TerminalBufferReach, TerminalFind, TerminalSearch,
    clear_terminal_find, run_terminal_find,
};
use kangentic_window_api::messages::sessions::{CloseHistoryView, OpenHistoryView};

use super::TerminalPane;
use super::page_terminal::PageTerminal;

/// How many lines a terminal keeps. That is about what the 2 MB of output hold that the terminal host has of a session.
const TERMINAL_SCROLLBACK_LINES: usize = 20_000;
/// The same while it shows a whole conversation.
const HISTORY_VIEW_SCROLLBACK_LINES: usize = 50_000;

type Hear<Told> = Rc<dyn Fn(Told)>;

/// Who hears of something, in the order they came.
struct Hearers<Told>(Rc<RefCell<BTreeMap<u64, Hear<Told>>>>);

impl<Told> Default for Hearers<Told> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<Told: Copy + 'static> Hearers<Told> {
    fn add(&self, hear: Hear<Told>) -> Registration {
        let mut hearers = self.0.borrow_mut();
        let key = hearers.last_key_value().map_or(0, |(key, _)| key + 1);
        hearers.insert(key, hear);
        let hearers = Rc::clone(&self.0);
        Registration::new(move || {
            let left = hearers.borrow_mut().remove(&key);
            drop(left);
        })
    }

    fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    fn tell(&self, told: Told) {
        let hearers: Vec<_> = self.0.borrow().values().cloned().collect();
        hearers.into_iter().for_each(|hear| hear(told));
    }
}

#[derive(Default)]
pub(super) struct FindState {
    search: RefCell<Option<Box<dyn TerminalSearch>>>,
    results: Hearers<FindResults>,
    buffer_changes: Hearers<()>,
    /// Whether the agent was asked for its whole conversation, and is not back on its own screen.
    is_history_open: Cell<bool>,
    /// What was searched while only the end of the output was there. It is searched again in all of it.
    waiting: RefCell<Option<(String, FindDirection)>>,
}

/// Drops the lines that a program's own screen was drawn over, and keeps this many from now on.
fn drop_hidden_lines(terminal: &dyn PageTerminal, lines: usize) {
    terminal.set_scrollback(0);
    terminal.set_scrollback(lines);
}

impl TerminalPane {
    pub(super) fn new_search(&self, terminal: &dyn PageTerminal) {
        self.find.search.replace(Some(terminal.new_search()));
    }

    /// Whether the agent was asked for its whole conversation, and the terminal shows that.
    pub(super) const fn is_conversation_open(&self) -> bool {
        self.find.is_history_open.get()
    }

    /// The terminal has the rest of the output now, so the find bar's numbers are others.
    pub(super) fn search_the_rest(&self) {
        let waiting = self.find.waiting.take();
        if let Some((query, direction)) = waiting {
            self.search(&query, direction);
        }
        self.find.buffer_changes.tell(());
    }

    /// The rest of the output did not come. What was found without it stands.
    pub(super) fn search_no_rest(&self) {
        self.find.waiting.take();
    }

    /// Whether a find bar is open over the terminal.
    pub(super) fn is_finding(&self) -> bool {
        !self.find.results.is_empty()
    }

    /// How many lines the terminal keeps now.
    pub(super) fn scrollback_lines(&self) -> usize {
        if self.find.is_history_open.get() {
            HISTORY_VIEW_SCROLLBACK_LINES
        } else {
            TERMINAL_SCROLLBACK_LINES
        }
    }

    /// The matches of the running search are others now.
    pub fn found(&self, results: FindResults) {
        self.find.results.tell(results);
    }

    /// A program took the whole screen, or gave it back.
    pub fn buffer_changed(&self) {
        // Until the terminal is the pane's own nobody can have asked for a conversation.
        if let Some(terminal) = self.terminal()
            && self.find.is_history_open.get()
        {
            if terminal.place().is_alternate {
                self.find.is_history_open.set(false);
                drop_hidden_lines(&*terminal, TERMINAL_SCROLLBACK_LINES);
            } else {
                drop_hidden_lines(&*terminal, HISTORY_VIEW_SCROLLBACK_LINES);
            }
        }
        self.find.buffer_changes.tell(());
    }

    async fn open_conversation(
        self: Rc<Self>,
        terminal: Rc<dyn PageTerminal>,
        session_id: String,
    ) -> bool {
        self.find.is_history_open.set(true);
        let opened = self.frame.ask(OpenHistoryView { session_id }).await;
        // A question that failed is one that did not open it.
        if matches!(opened, Ok(HistoryViewOpenResult::Opened)) {
            return true;
        }
        if self.find.is_history_open.replace(false) {
            let is_same = self
                .terminal()
                .is_some_and(|now| Rc::ptr_eq(&now, &terminal));
            if is_same {
                terminal.set_scrollback(TERMINAL_SCROLLBACK_LINES);
            }
        }
        false
    }

    /// Puts the agent back on its own screen. A failure is nobody's concern.
    fn close_conversation(&self, session_id: String) {
        drop(self.frame.ask(CloseHistoryView { session_id }));
    }

    /// Ends the search with the terminal.
    pub(super) fn leave_find(&self, session_id: Option<String>) {
        if let Some(session_id) = session_id
            && self.find.is_history_open.replace(false)
        {
            self.close_conversation(session_id);
        }
    }

    pub(super) fn forget_search(&self) {
        drop(self.find.search.take());
    }

    fn search(&self, query: &str, direction: FindDirection) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        // Whoever hears of the matches may end the search, so nothing is borrowed while it runs.
        let Some(search) = self.find.search.take() else {
            return;
        };
        let background = self.background.borrow().clone();
        let warning_color = terminal.warning_color();
        run_terminal_find(
            &*search,
            query,
            direction,
            &warning_color,
            Some(&background),
        );
        let mut kept = self.find.search.borrow_mut();
        if kept.is_none() {
            *kept = Some(search);
        } else {
            drop(kept);
            search.dispose();
        }
    }
}

impl TerminalFind for TerminalPane {
    fn find(&self, query: &str, direction: FindDirection) {
        self.load_the_rest();
        if self.is_loading_the_rest() {
            let asked = (query.to_owned(), direction);
            self.find.waiting.replace(Some(asked));
        }
        self.search(query, direction);
    }

    fn clear(&self) {
        self.find.waiting.take();
        let terminal = self.terminal();
        let search = self.find.search.take();
        clear_terminal_find(
            terminal
                .as_ref()
                .map(|terminal| || terminal.clear_selection()),
            search,
        );
        if let Some(terminal) = terminal {
            self.new_search(&*terminal);
        }
    }

    fn focus_terminal(&self) {
        self.focus();
    }

    fn read_reach(&self) -> TerminalBufferReach {
        self.terminal()
            .map_or_else(TerminalBufferReach::default, |terminal| {
                let place = terminal.place();
                TerminalBufferReach::new(place.is_alternate, place.base_y, place.cursor_y)
            })
    }

    fn open_history(&self) -> LocalBoxFuture<'static, bool> {
        let terminal = self
            .terminal()
            .filter(|terminal| terminal.place().is_alternate);
        let (Some(pane), Some(terminal), Some(session_id)) =
            (self.itself.upgrade(), terminal, self.session_id())
        else {
            return Box::pin(ready(false));
        };
        let opened = self.start(pane.open_conversation(terminal, session_id));
        Box::pin(opened)
    }

    fn close_history(&self) {
        // The agent gives its screen back in its own time, and only then the conversation is closed.
        if let Some(session_id) = self.session_id()
            && self.find.is_history_open.get()
        {
            self.close_conversation(session_id);
        }
    }

    fn on_results(&self, listener: Box<dyn Fn(FindResults)>) -> Registration {
        // Whoever listens is a find bar that has opened. What the user marked would be gone with the old lines, so then
        // the first search gets the rest.
        let has_selection = |terminal: Rc<dyn PageTerminal>| terminal.has_selection();
        if !self.terminal().is_some_and(has_selection) {
            self.load_the_rest();
        }
        self.find.results.add(listener.into())
    }

    fn on_buffer_change(&self, listener: Box<dyn Fn()>) -> Registration {
        self.find.buffer_changes.add(Rc::new(move |()| listener()))
    }
}
