//! The app's handles, on any thread: a pane, and a popup the app has not decided on.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_browser_pane::{
    Answer, CdpEvents, Pane, PaneError, PaneSetup, PaneState, Place, PopupOpener, Rect, Reply,
    ReplyTo, Tint, cdp_events, reply, scroll_bars_back,
};
use serde_json::Value;

use super::desk::{Desk, Line, lock};
use super::devtools;
use crate::link::{PaneId, ToHelper};

pub(super) struct ChromiumPane {
    id: PaneId,
    line: Arc<Line>,
    state: Arc<Mutex<PaneState>>,
    /// Numbers for the DevTools commands and the subscriptions.
    next: AtomicU64,
}

impl ChromiumPane {
    pub(super) fn new(id: PaneId, line: Arc<Line>, state: Arc<Mutex<PaneState>>) -> Self {
        Self {
            id,
            line,
            state,
            next: AtomicU64::new(1),
        }
    }

    fn next_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    fn ask(&self, work: impl FnOnce(&mut Desk, ReplyTo<()>) + Send + 'static) -> Reply<()> {
        let (to, answer) = reply();
        self.line.post(move |desk| work(desk, to));
        answer
    }

    fn page(&self, message: ToHelper) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.page(pane, &message, to))
    }
}

impl Drop for ChromiumPane {
    fn drop(&mut self) {
        let pane = self.id;
        self.line
            .post(move |desk| desk.close(pane, &PaneError::Closed));
    }
}

impl Pane for ChromiumPane {
    fn state(&self) -> PaneState {
        lock(&self.state).clone()
    }

    fn place(&self, bounds: Rect) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.place(pane, bounds, to))
    }

    fn cut(&self, holes: Vec<Rect>) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.cut(pane, holes, to))
    }

    fn show(&self) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.show(pane, true, to))
    }

    fn take_input(&self, takes: bool) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.take_input(pane, takes, to))
    }

    fn tint(&self, tint: Tint) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.tint(pane, tint, to))
    }

    fn hide(&self) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.show(pane, false, to))
    }

    fn rest(&self, rests: bool) -> Reply<()> {
        let pane = self.id;
        let has_drawn = self.next_id();
        self.ask(move |desk, to| desk.rest(pane, rests, has_drawn, to))
    }

    fn raise(&self) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.raise(pane, to))
    }

    fn focus(&self) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.focus(pane, to))
    }

    fn move_to(&self, place: Place) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.move_to(pane, place, to))
    }

    fn window_moved(&self) -> Reply<()> {
        self.page(ToHelper::Moved { pane: self.id })
    }

    fn close(&self) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.close_and_answer(pane, to))
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        let (to, answer) = reply();
        let (pane, id) = (self.id, self.next_id());
        // Written here, so a large command takes the caller's time.
        let command = devtools::command(id, session, method, &params);
        let then = scroll_bars_back(method, &params)
            .map(|params| devtools::command(self.next_id(), None, "Runtime.evaluate", &params));
        self.line
            .post(move |desk| desk.send(pane, id, &command, then, to));
        Answer::from_text(answer)
    }

    fn events(&self, methods: &[&str]) -> Reply<CdpEvents> {
        let methods: HashSet<Arc<str>> = methods.iter().map(|method| Arc::from(*method)).collect();
        let (pane, id, line) = (self.id, self.next_id(), Arc::downgrade(&self.line));
        let (sender, events) = cdp_events(move || {
            if let Some(line) = line.upgrade() {
                line.post(move |desk| desk.unsubscribe(pane, id));
            }
        });
        let (to, answer) = reply();
        self.line
            .post(move |desk| desk.subscribe(pane, id, methods, sender, events, to));
        answer
    }

    fn navigate(&self, url: &str) -> Reply<()> {
        self.page(ToHelper::Navigate {
            pane: self.id,
            url: url.to_owned(),
        })
    }

    fn reload(&self) -> Reply<()> {
        self.page(ToHelper::Reload { pane: self.id })
    }

    fn stop(&self) -> Reply<()> {
        self.page(ToHelper::Stop { pane: self.id })
    }

    fn go_back(&self) -> Reply<()> {
        self.page(ToHelper::Back { pane: self.id })
    }

    fn go_forward(&self) -> Reply<()> {
        self.page(ToHelper::Forward { pane: self.id })
    }

    fn set_zoom(&self, factor: f64) -> Reply<()> {
        let pane = self.id;
        self.ask(move |desk, to| desk.set_zoom(pane, factor, to))
    }

    fn set_muted(&self, is_muted: bool) -> Reply<()> {
        self.page(ToHelper::Mute {
            pane: self.id,
            is_muted,
        })
    }

    fn set_user_agent(&self, user_agent: &str) -> Reply<()> {
        self.page(ToHelper::UserAgent {
            pane: self.id,
            user_agent: user_agent.to_owned(),
        })
    }
}

/// What became of a popup a page's script waits for.
pub(super) enum Fate {
    /// The app is being asked right now.
    Asking,
    /// The app opened it while it was asked.
    Opened(Box<PaneSetup>, ReplyTo<Arc<dyn Pane>>),
    Dropped,
    /// The app kept it to decide later, and its page is there. Or that is over too.
    Kept,
}

/// The half of a popup request the app holds.
pub(super) struct HeldPopup {
    line: Arc<Line>,
    kind: Held,
}

enum Held {
    Window {
        popup: PaneId,
        fate: Arc<Mutex<Fate>>,
    },
    /// A link for a tab of its own. Nothing is made before the app opens it.
    Link {
        opener: PaneId,
        url: String,
    },
    Taken,
}

impl HeldPopup {
    pub(super) fn new(popup: PaneId, line: Arc<Line>) -> (Self, Arc<Mutex<Fate>>) {
        let fate = Arc::new(Mutex::new(Fate::Asking));
        let kind = Held::Window {
            popup,
            fate: Arc::clone(&fate),
        };
        (Self { line, kind }, fate)
    }

    pub(super) fn link(opener: PaneId, url: String, line: Arc<Line>) -> Self {
        Self {
            line,
            kind: Held::Link { opener, url },
        }
    }
}

impl PopupOpener for HeldPopup {
    fn open(mut self: Box<Self>, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        let (to, answer) = reply();
        match std::mem::replace(&mut self.kind, Held::Taken) {
            Held::Window { popup, fate } => {
                let mut fate = lock(&fate);
                if matches!(*fate, Fate::Asking) {
                    *fate = Fate::Opened(Box::new(setup), to);
                } else {
                    self.line
                        .post(move |desk| desk.open_popup(popup, setup, to));
                }
            }
            Held::Link { opener, url } => self
                .line
                .post(move |desk| desk.open_link(opener, url, setup, to)),
            Held::Taken => {}
        }
        answer
    }
}

impl Drop for HeldPopup {
    fn drop(&mut self) {
        if let Held::Window { popup, fate } = &self.kind {
            let mut fate = lock(fate);
            if matches!(*fate, Fate::Asking) {
                *fate = Fate::Dropped;
            } else {
                let popup = *popup;
                self.line.post(move |desk| desk.drop_popup(popup));
            }
        }
    }
}
