//! `history-view.ts`: opens an agent's own history view for the find bar, and closes it again.
//!
//! The agent has to be asked with keys. A key typed into the wrong view lands in its prompt, so every key waits
//! for the screen that takes it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::Duration;

use kangentic_shared_types::HistoryViewOpenResult as Opening;
use tokio::time::{Instant, sleep};

use super::agent::HistoryView;

/// What the views ask of the host.
pub trait HistoryViewHost {
    fn view_for(&self, session_id: &str) -> Option<Rc<dyn HistoryView>>;
    fn screen_rows(&self, session_id: &str) -> Vec<String>;
    fn in_alt_screen(&self, session_id: &str) -> bool;
    /// Types into the agent. False when its terminal takes nothing any more.
    fn write(&self, session_id: &str, keys: &str) -> bool;
}

/// How long a view may take.
#[derive(Debug, Clone, Copy)]
pub struct HistoryViewTiming {
    /// To show.
    pub show_wait: Duration,
    /// To write the conversation out.
    pub write_out_wait: Duration,
    pub poll: Duration,
}

pub const HISTORY_VIEW_TIMING: HistoryViewTiming = HistoryViewTiming {
    show_wait: Duration::from_millis(2_000),
    write_out_wait: Duration::from_millis(5_000),
    poll: Duration::from_millis(50),
};

/// A view that nobody recognizes is told from a spinner by this many changed rows.
const MOVED_ROWS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Opening,
    Open,
    Closing,
}

#[derive(Debug)]
struct Mark {
    phase: Cell<Phase>,
    close_requested: Cell<bool>,
    /// The agent still has to be sent back once it has written out.
    toggle_on_write_out: Cell<bool>,
}

/// The sessions whose history view opens, is open or closes. Lives on a tokio `LocalSet`.
#[derive(Debug)]
pub struct HistoryViews {
    marks: RefCell<HashMap<String, Rc<Mark>>>,
    timing: HistoryViewTiming,
}

impl HistoryViews {
    #[must_use]
    pub fn new(timing: HistoryViewTiming) -> Rc<Self> {
        Rc::new(Self {
            marks: RefCell::default(),
            timing,
        })
    }

    #[must_use]
    pub fn is_active(&self, session_id: &str) -> bool {
        self.marks.borrow().contains_key(session_id)
    }

    /// Brings the agent to write its whole conversation out.
    pub async fn open(
        self: Rc<Self>,
        host: Rc<impl HistoryViewHost>,
        session_id: String,
    ) -> Opening {
        let session_id = session_id.as_str();
        let Some(view) = host.view_for(session_id) else {
            return Opening::Unsupported;
        };
        if let Some(closing) = self
            .mark(session_id)
            .filter(|mark| mark.phase.get() == Phase::Closing)
        {
            let is_over = || !self.is_marked(session_id, &closing);
            if !self.wait_for(is_over, self.timing.write_out_wait * 2).await {
                return Opening::DidNotOpen;
            }
        }
        if let Some(existing) = self.mark(session_id) {
            existing.close_requested.set(false);
            if existing.phase.get() == Phase::Open {
                return Opening::Opened;
            }
            return self.wait_until_open(session_id).await;
        }
        if !host.in_alt_screen(session_id) {
            return Opening::NotFullscreen;
        }
        let mark = Rc::new(Mark {
            phase: Cell::new(Phase::Opening),
            close_requested: Cell::new(false),
            toggle_on_write_out: Cell::new(false),
        });
        self.marks
            .borrow_mut()
            .insert(session_id.to_owned(), Rc::clone(&mark));

        let first_look = host.screen_rows(session_id);
        let toggled = !view.is_showing(&first_look);
        if toggled
            && let Err(result) = self
                .show(&*host, session_id, &mark, &*view, &first_look)
                .await
        {
            return result;
        }
        if !host.write(session_id, view.write_out_keys()) {
            return self.abandon(session_id, Opening::NotRunning);
        }
        let wrote_out = self
            .wait_for(
                || !host.in_alt_screen(session_id),
                self.timing.write_out_wait,
            )
            .await;
        if !self.is_marked(session_id, &mark) {
            return Opening::NotRunning;
        }
        if !wrote_out {
            self.back_out(&*host, session_id, &mark, &*view, toggled)
                .await;
            return Opening::DidNotOpen;
        }
        mark.phase.set(Phase::Open);
        if mark.close_requested.get() {
            self.close(&*host, session_id);
        }
        Opening::Opened
    }

    /// Toggles the view and waits until it shows. An error is the answer of the whole opening.
    async fn show(
        &self,
        host: &impl HistoryViewHost,
        session_id: &str,
        mark: &Rc<Mark>,
        view: &dyn HistoryView,
        first_look: &[String],
    ) -> Result<(), Opening> {
        sleep(self.timing.poll).await;
        if !self.is_marked(session_id, mark) {
            return Err(Opening::NotRunning);
        }
        if !host.in_alt_screen(session_id) {
            return Err(self.abandon(session_id, Opening::NotFullscreen));
        }
        let before = host.screen_rows(session_id);
        // A row that changes by itself, such as a spinner, says nothing about the toggle.
        let volatile = changed_rows(first_look, &before);
        if !host.write(session_id, view.toggle_keys()) {
            return Err(self.abandon(session_id, Opening::NotRunning));
        }
        let is_showing = || view.is_showing(&host.screen_rows(session_id));
        let shown = self.wait_for(is_showing, self.timing.show_wait).await;
        if !self.is_marked(session_id, mark) {
            return Err(Opening::NotRunning);
        }
        if shown {
            return Ok(());
        }
        if screen_moved(&before, &host.screen_rows(session_id), &volatile) {
            host.write(session_id, view.toggle_keys());
            return Err(self.abandon(session_id, Opening::UnrecognizedView));
        }
        Err(self.abandon(session_id, Opening::DidNotOpen))
    }

    /// Leaves a view that did not write out in time. It may still do so, and the mark stays for that.
    async fn back_out(
        self: &Rc<Self>,
        host: &impl HistoryViewHost,
        session_id: &str,
        mark: &Rc<Mark>,
        view: &dyn HistoryView,
        toggled: bool,
    ) {
        let backed_out = toggled
            && view.is_showing(&host.screen_rows(session_id))
            && host.write(session_id, view.toggle_keys());
        mark.toggle_on_write_out.set(!backed_out);
        self.start_closing(session_id, mark);
        if !backed_out {
            return;
        }
        let is_back = || {
            !self.is_marked(session_id, mark)
                || (host.in_alt_screen(session_id)
                    && !view.is_showing(&host.screen_rows(session_id)))
        };
        if self.wait_for(is_back, self.timing.show_wait).await {
            self.unmark(session_id, mark);
        }
    }

    /// Sends the agent back to its prompt.
    pub fn close(self: &Rc<Self>, host: &impl HistoryViewHost, session_id: &str) {
        let Some(mark) = self.mark(session_id) else {
            return;
        };
        match mark.phase.get() {
            Phase::Closing => {}
            Phase::Opening => mark.close_requested.set(true),
            Phase::Open => {
                let went_back = host.view_for(session_id).is_some_and(|view| {
                    !host.in_alt_screen(session_id) && host.write(session_id, view.toggle_keys())
                });
                if went_back {
                    self.start_closing(session_id, &mark);
                } else {
                    self.remove(session_id);
                }
            }
        }
    }

    /// The agent draws its own screen again.
    pub fn note_alt_screen_enter(&self, session_id: &str) {
        let is_opening = |mark: Rc<Mark>| mark.phase.get() == Phase::Opening;
        if !self.mark(session_id).is_some_and(is_opening) {
            self.remove(session_id);
        }
    }

    /// The agent wrote out, if late.
    pub fn note_alt_screen_exit(&self, host: &impl HistoryViewHost, session_id: &str) {
        let Some(mark) = self.mark(session_id) else {
            return;
        };
        if mark.phase.get() == Phase::Closing
            && mark.toggle_on_write_out.replace(false)
            && let Some(view) = host.view_for(session_id)
        {
            host.write(session_id, view.toggle_keys());
        }
    }

    /// Closes the views of the sessions no window shows.
    pub fn close_unwatched(
        self: &Rc<Self>,
        host: &impl HistoryViewHost,
        is_watched: impl Fn(&str) -> bool,
    ) {
        let marked: Vec<String> = self.marks.borrow().keys().cloned().collect();
        for session_id in marked.iter().filter(|session_id| !is_watched(session_id)) {
            self.close(host, session_id);
        }
    }

    pub fn remove(&self, session_id: &str) {
        self.marks.borrow_mut().remove(session_id);
    }

    fn mark(&self, session_id: &str) -> Option<Rc<Mark>> {
        self.marks.borrow().get(session_id).cloned()
    }

    /// Whether the session's mark is still this one, and not that of a later terminal.
    fn is_marked(&self, session_id: &str, mark: &Rc<Mark>) -> bool {
        self.mark(session_id)
            .is_some_and(|current| Rc::ptr_eq(&current, mark))
    }

    fn unmark(&self, session_id: &str, mark: &Rc<Mark>) {
        if self.is_marked(session_id, mark) {
            self.remove(session_id);
        }
    }

    fn abandon(&self, session_id: &str, result: Opening) -> Opening {
        self.remove(session_id);
        result
    }

    /// The mark goes when the agent is back on its screen, and after a while in any case.
    fn start_closing(self: &Rc<Self>, session_id: &str, mark: &Rc<Mark>) {
        mark.phase.set(Phase::Closing);
        let (views, mark) = (Rc::downgrade(self), Rc::clone(mark));
        let (session_id, wait) = (session_id.to_owned(), self.timing.write_out_wait);
        tokio::task::spawn_local(async move {
            sleep(wait).await;
            if let Some(views) = views.upgrade() {
                views.unmark(&session_id, &mark);
            }
        });
    }

    async fn wait_until_open(&self, session_id: &str) -> Opening {
        let phase = || self.mark(session_id).map(|mark| mark.phase.get());
        let budget = self.timing.show_wait + self.timing.write_out_wait + self.timing.poll;
        let settled = self
            .wait_for(|| phase() != Some(Phase::Opening), budget)
            .await;
        if settled && phase() == Some(Phase::Open) {
            Opening::Opened
        } else {
            Opening::DidNotOpen
        }
    }

    async fn wait_for(&self, condition: impl Fn() -> bool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !condition() {
            if Instant::now() >= deadline {
                return false;
            }
            sleep(self.timing.poll).await;
        }
        true
    }
}

fn changed_rows(first: &[String], second: &[String]) -> BTreeSet<usize> {
    (0..first.len().max(second.len()))
        .filter(|&index| first.get(index) != second.get(index))
        .collect()
}

fn screen_moved(before: &[String], after: &[String], volatile: &BTreeSet<usize>) -> bool {
    before.len() != after.len()
        || changed_rows(before, after).difference(volatile).count() >= MOVED_ROWS
}

/// The cases of `history-view.test.ts`. The footer check of Claude Code is its adapter's, so the agent here has
/// one of its own.
#[cfg(test)]
mod tests {
    use futures_util::future::join;

    use super::*;
    use crate::spawn::testing::on_local_set;

    const SESSION: &str = "session-1";
    const TOGGLE: &str = "\x0f";
    const FOOTER: &str = "Showing detailed transcript";

    struct View;

    impl HistoryView for View {
        fn toggle_keys(&self) -> &str {
            TOGGLE
        }

        fn write_out_keys(&self) -> &str {
            "["
        }

        fn is_showing(&self, screen_rows: &[String]) -> bool {
            screen_rows.iter().any(|row| row.contains(FOOTER))
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Showing {
        Prompt,
        Transcript,
        WrittenOut,
    }

    type Rows = Box<dyn Fn(&Agent) -> Vec<String>>;

    type OnWrite = Box<dyn Fn(&str)>;

    /// Answers the keys as Claude Code does. What it does not take as a command lands in its prompt.
    struct Agent {
        showing: Cell<Showing>,
        typed_into_prompt: RefCell<String>,
        writes: RefCell<Vec<String>>,
        live: Cell<bool>,
        /// It ignores the keys, as a dialog does that takes typed text.
        answers: bool,
        writes_out: Cell<bool>,
        has_view: bool,
        rows: Rows,
        /// Grows with each look at the screen.
        frame: Cell<usize>,
        alt_screen_checks: Cell<usize>,
        /// The check at which it is off the alternate screen for once.
        left_at_check: Option<usize>,
        on_write: RefCell<Option<OnWrite>>,
        refuses: Option<&'static str>,
    }

    fn lines(rows: &[&str]) -> Vec<String> {
        rows.iter().map(|row| (*row).to_owned()).collect()
    }

    fn prompt() -> Vec<String> {
        lines(&["Done.", "----", "> ", "----", "  auto mode on"])
    }

    fn transcript() -> Vec<String> {
        lines(&[
            "Crunched for 32m 38s",
            "",
            "----",
            &format!("  {FOOTER} - ctrl+o"),
            "",
        ])
    }

    impl Default for Agent {
        fn default() -> Self {
            Self {
                showing: Cell::new(Showing::Prompt),
                typed_into_prompt: RefCell::default(),
                writes: RefCell::default(),
                live: Cell::new(true),
                answers: true,
                writes_out: Cell::new(true),
                has_view: true,
                rows: Box::new(|agent| match agent.showing.get() {
                    Showing::Transcript => transcript(),
                    _ => prompt(),
                }),
                frame: Cell::new(0),
                alt_screen_checks: Cell::new(0),
                left_at_check: None,
                on_write: RefCell::default(),
                refuses: None,
            }
        }
    }

    impl Agent {
        fn press(&self, key: char) {
            match (key, self.showing.get()) {
                _ if !self.answers => self.typed_into_prompt.borrow_mut().push(key),
                ('\x0f', Showing::Prompt) => self.showing.set(Showing::Transcript),
                ('\x0f', _) => self.showing.set(Showing::Prompt),
                ('[', Showing::Transcript) => {
                    if self.writes_out.get() {
                        self.showing.set(Showing::WrittenOut);
                    }
                }
                (_, Showing::Prompt) => self.typed_into_prompt.borrow_mut().push(key),
                _ => {}
            }
        }

        fn writes(&self) -> Vec<String> {
            self.writes.borrow().clone()
        }

        fn has_typed(&self, key: &str) -> bool {
            self.writes.borrow().iter().any(|written| written == key)
        }

        /// A row that is another on each look.
        fn spinner(&self) -> String {
            self.frame.set(self.frame.get() + 1);
            format!("Thinking ({}s)", self.frame.get())
        }
    }

    impl HistoryViewHost for Agent {
        fn view_for(&self, _session_id: &str) -> Option<Rc<dyn HistoryView>> {
            self.has_view.then(|| Rc::new(View) as Rc<dyn HistoryView>)
        }

        fn screen_rows(&self, _session_id: &str) -> Vec<String> {
            (self.rows)(self)
        }

        fn in_alt_screen(&self, _session_id: &str) -> bool {
            self.alt_screen_checks.set(self.alt_screen_checks.get() + 1);
            self.left_at_check != Some(self.alt_screen_checks.get())
                && self.showing.get() != Showing::WrittenOut
        }

        fn write(&self, _session_id: &str, keys: &str) -> bool {
            if !self.live.get() || self.refuses == Some(keys) {
                return false;
            }
            self.writes.borrow_mut().push(keys.to_owned());
            keys.chars().for_each(|key| self.press(key));
            if let Some(on_write) = &*self.on_write.borrow() {
                on_write(keys);
            }
            true
        }
    }

    struct Fixture {
        agent: Rc<Agent>,
        views: Rc<HistoryViews>,
    }

    fn with(agent: Agent) -> Fixture {
        Fixture {
            agent: Rc::new(agent),
            views: HistoryViews::new(HISTORY_VIEW_TIMING),
        }
    }

    impl Fixture {
        fn open(&self) -> impl Future<Output = Opening> + use<> {
            Rc::clone(&self.views).open(Rc::clone(&self.agent), SESSION.to_owned())
        }

        fn close(&self) {
            self.views.close(&*self.agent, SESSION);
        }

        fn is_active(&self) -> bool {
            self.views.is_active(SESSION)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn opens_the_view_waits_for_it_and_writes_the_conversation_out() {
        on_local_set(async {
            let test = with(Agent::default());
            assert_eq!(test.open().await, Opening::Opened);
            assert_eq!(test.agent.writes(), [TOGGLE, "["]);
            assert_eq!(test.agent.showing.get(), Showing::WrittenOut);
            assert_eq!(*test.agent.typed_into_prompt.borrow(), "");
            assert!(test.is_active());
            // A second bar is served from the same view.
            assert_eq!(test.open().await, Opening::Opened);
            assert_eq!(test.agent.writes(), [TOGGLE, "["]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_view_the_user_already_opened_is_not_toggled() {
        on_local_set(async {
            let test = with(Agent {
                showing: Cell::new(Showing::Transcript),
                ..Agent::default()
            });
            assert_eq!(test.open().await, Opening::Opened);
            assert_eq!(test.agent.writes(), ["["]);
        })
        .await;
    }

    /// Opens a view that does not come to be, and says what was typed.
    async fn failed_opening(agent: Agent) -> (Opening, Vec<String>) {
        on_local_set(async {
            let test = with(agent);
            let result = test.open().await;
            assert!(!test.is_active());
            (result, test.agent.writes())
        })
        .await
    }

    #[tokio::test(start_paused = true)]
    async fn types_nothing_more_when_the_view_never_shows() {
        let silent = || Agent {
            answers: false,
            ..Agent::default()
        };
        let only_a_spinner = Agent {
            rows: Box::new(|agent| {
                let mut rows = prompt();
                rows[0] = agent.spinner();
                rows
            }),
            ..silent()
        };
        for agent in [silent(), only_a_spinner] {
            let failed = failed_opening(agent).await;
            assert_eq!(failed, (Opening::DidNotOpen, lines(&[TOGGLE])));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sends_the_agent_back_from_a_view_nobody_recognizes() {
        let reworded = || lines(&["", "----", "  Viewing transcript", "line one", "line two"]);
        let still = Agent {
            rows: Box::new(move |agent| match agent.showing.get() {
                Showing::Transcript => reworded(),
                _ => prompt(),
            }),
            ..Agent::default()
        };
        let beside_a_spinner = Agent {
            rows: Box::new(move |agent| {
                let mut rows = match agent.showing.get() {
                    Showing::Transcript => reworded(),
                    _ => prompt(),
                };
                rows[0] = agent.spinner();
                rows
            }),
            ..Agent::default()
        };
        for agent in [still, beside_a_spinner] {
            let failed = failed_opening(agent).await;
            assert_eq!(
                failed,
                (Opening::UnrecognizedView, lines(&[TOGGLE, TOGGLE]))
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn three_changed_rows_beside_a_spinner_count_as_a_view_and_two_do_not() {
        let changes = |changed: usize, extra: usize| Agent {
            answers: false,
            rows: Box::new(move |agent| {
                let mut rows = prompt();
                rows[0] = agent.spinner();
                if agent.has_typed(TOGGLE) {
                    rows[1..=changed].fill("changed".to_owned());
                    rows.extend(vec!["one more".to_owned(); extra]);
                }
                rows
            }),
            ..Agent::default()
        };
        assert_eq!(failed_opening(changes(2, 0)).await.0, Opening::DidNotOpen);
        assert_eq!(
            failed_opening(changes(3, 0)).await.0,
            Opening::UnrecognizedView
        );
        assert_eq!(
            failed_opening(changes(0, 1)).await.0,
            Opening::UnrecognizedView
        );
    }

    #[tokio::test(start_paused = true)]
    async fn backs_out_of_a_view_that_never_writes_out() {
        let agent = Agent {
            writes_out: Cell::new(false),
            ..Agent::default()
        };
        let failed = failed_opening(agent).await;
        assert_eq!(failed, (Opening::DidNotOpen, lines(&[TOGGLE, "[", TOGGLE])));
    }

    #[tokio::test(start_paused = true)]
    async fn refuses_what_cannot_open_and_types_nothing() {
        let unsupported = Agent {
            has_view: false,
            ..Agent::default()
        };
        assert_eq!(
            failed_opening(unsupported).await,
            (Opening::Unsupported, vec![])
        );
        let classic = Agent {
            showing: Cell::new(Showing::WrittenOut),
            ..Agent::default()
        };
        assert_eq!(
            failed_opening(classic).await,
            (Opening::NotFullscreen, vec![])
        );
        let gone = Agent {
            live: Cell::new(false),
            ..Agent::default()
        };
        assert_eq!(failed_opening(gone).await, (Opening::NotRunning, vec![]));
        let gone_later = Agent {
            refuses: Some("["),
            ..Agent::default()
        };
        assert_eq!(
            failed_opening(gone_later).await,
            (Opening::NotRunning, lines(&[TOGGLE]))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_agent_that_leaves_its_screen_in_the_first_look_can_be_asked_again() {
        on_local_set(async {
            let test = with(Agent {
                left_at_check: Some(2),
                ..Agent::default()
            });
            assert_eq!(test.open().await, Opening::NotFullscreen);
            assert_eq!(test.agent.writes(), [""; 0]);
            assert!(!test.is_active());
            assert_eq!(test.open().await, Opening::Opened);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn stops_typing_when_the_session_goes() {
        on_local_set(async {
            let test = with(Agent::default());
            let (result, ()) = join(test.open(), async { test.views.remove(SESSION) }).await;
            assert_eq!(result, Opening::NotRunning);
            assert_eq!(test.agent.writes(), [""; 0]);

            let views = Rc::clone(&test.views);
            *test.agent.on_write.borrow_mut() = Some(Box::new(move |keys| {
                if keys == TOGGLE {
                    views.remove(SESSION);
                }
            }));
            assert_eq!(test.open().await, Opening::NotRunning);
            assert_eq!(test.agent.writes(), [TOGGLE]);
            assert!(!test.is_active());

            // While it writes out.
            let test = with(Agent::default());
            let views = Rc::clone(&test.views);
            *test.agent.on_write.borrow_mut() = Some(Box::new(move |keys| {
                if keys == "[" {
                    views.remove(SESSION);
                }
            }));
            assert_eq!(test.open().await, Opening::NotRunning);
            assert_eq!(test.agent.writes(), [TOGGLE, "["]);
            assert!(!test.is_active());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn two_openings_share_one_view_and_one_failure() {
        on_local_set(async {
            let test = with(Agent::default());
            let both = join(test.open(), test.open()).await;
            assert_eq!(both, (Opening::Opened, Opening::Opened));
            assert_eq!(test.agent.writes(), [TOGGLE, "["]);

            let test = with(Agent {
                answers: false,
                ..Agent::default()
            });
            let both = join(test.open(), test.open()).await;
            assert_eq!(both, (Opening::DidNotOpen, Opening::DidNotOpen));
            assert_eq!(test.agent.writes(), [TOGGLE]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn closing_sends_the_agent_back_and_its_return_ends_the_view() {
        on_local_set(async {
            let test = with(Agent::default());
            test.close();
            assert_eq!(test.agent.writes(), [""; 0]);

            test.open().await;
            test.close();
            assert_eq!(test.agent.writes(), [TOGGLE, "[", TOGGLE]);
            assert_eq!(test.agent.showing.get(), Showing::Prompt);
            assert!(test.is_active());
            // It opens again only once the agent is back.
            let reopen = join(test.open(), async {
                assert_eq!(test.agent.writes().len(), 3);
                test.views.note_alt_screen_enter(SESSION);
                assert!(!test.is_active());
            });
            assert_eq!(reopen.await.0, Opening::Opened);
            assert_eq!(test.agent.writes(), [TOGGLE, "[", TOGGLE, TOGGLE, "["]);

            // With no sign of its return, the mark goes after a while.
            test.close();
            sleep(HISTORY_VIEW_TIMING.write_out_wait - Duration::from_millis(1)).await;
            assert!(test.is_active());
            sleep(Duration::from_millis(2)).await;
            assert!(!test.is_active());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn closing_types_nothing_when_the_user_left_the_view_or_the_terminal_is_gone() {
        on_local_set(async {
            for told in [true, false] {
                let test = with(Agent::default());
                test.open().await;
                test.agent.showing.set(Showing::Prompt);
                if told {
                    test.views.note_alt_screen_enter(SESSION);
                }
                test.close();
                assert_eq!(test.agent.writes(), [TOGGLE, "["]);
                assert!(!test.is_active());
            }
            let test = with(Agent::default());
            test.open().await;
            test.agent.live.set(false);
            test.close();
            assert!(!test.is_active());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_view_given_up_while_it_opens_closes_unless_another_bar_wants_it() {
        on_local_set(async {
            let test = with(Agent::default());
            let (result, ()) = join(test.open(), async { test.close() }).await;
            assert_eq!(result, Opening::Opened);
            assert_eq!(test.agent.writes(), [TOGGLE, "[", TOGGLE]);

            let test = with(Agent::default());
            let second = async {
                test.close();
                test.open().await
            };
            assert_eq!(
                join(test.open(), second).await,
                (Opening::Opened, Opening::Opened)
            );
            assert_eq!(test.agent.writes(), [TOGGLE, "["]);
            assert!(test.is_active());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_close_types_nothing_and_an_opening_outlives_the_agents_screen() {
        on_local_set(async {
            let test = with(Agent::default());
            let entered = async { test.views.note_alt_screen_enter(SESSION) };
            assert_eq!(join(test.open(), entered).await.0, Opening::Opened);
            assert!(test.is_active());
            test.close();
            test.close();
            assert_eq!(test.agent.writes(), [TOGGLE, "[", TOGGLE]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_view_that_was_not_left_waits_for_the_late_write_out() {
        on_local_set(async {
            // The user opened the first one, so it is not toggled. The second takes no key when it is.
            for is_the_users in [true, false] {
                let showing = if is_the_users {
                    Showing::Transcript
                } else {
                    Showing::Prompt
                };
                let test = with(Agent {
                    showing: Cell::new(showing),
                    writes_out: Cell::new(false),
                    ..Agent::default()
                });
                if !is_the_users {
                    let agent = Rc::downgrade(&test.agent);
                    *test.agent.on_write.borrow_mut() = Some(Box::new(move |keys| {
                        if let Some(agent) = agent.upgrade().filter(|_| keys == "[") {
                            agent.live.set(false);
                        }
                    }));
                }
                assert_eq!(test.open().await, Opening::DidNotOpen);
                assert!(test.is_active());
                let typed = test.agent.writes();
                assert_eq!(typed.last().unwrap(), "[");
                test.agent.live.set(true);
                for _ in 0..2 {
                    test.views.note_alt_screen_exit(&*test.agent, SESSION);
                }
                assert_eq!(
                    test.agent.writes(),
                    [&typed[..], &[TOGGLE.to_owned()]].concat()
                );
            }
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_late_write_out_is_toggled_back_once_and_not_after_the_wait() {
        on_local_set(async {
            for waits in [false, true] {
                // The view is gone when the wait for the write-out runs out.
                let test = with(Agent {
                    writes_out: Cell::new(false),
                    rows: Box::new(|agent| {
                        if agent.has_typed(TOGGLE) && !agent.has_typed("[") {
                            transcript()
                        } else {
                            prompt()
                        }
                    }),
                    ..Agent::default()
                });
                assert_eq!(test.open().await, Opening::DidNotOpen);
                assert!(test.is_active());
                assert_eq!(test.agent.writes(), [TOGGLE, "["]);
                if waits {
                    sleep(HISTORY_VIEW_TIMING.write_out_wait * 2).await;
                    assert!(!test.is_active());
                }
                test.views.note_alt_screen_exit(&*test.agent, SESSION);
                test.views.note_alt_screen_exit(&*test.agent, SESSION);
                assert_eq!(test.agent.writes().len(), if waits { 2 } else { 3 });
            }
        })
        .await;
    }
}
