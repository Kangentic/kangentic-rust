//! What is left to commit, push or merge in a checkout, read once for every place that shows it.

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::{schedule_update, use_hook};
use dioxus::prelude::use_context;
use indexmap::IndexMap;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_types::{GitWorkPrHead, GitWorkState, GitWorkStateInput};
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::{Store, Subscription};
use kangentic_ui_utils_text::page::{TimerId, Timers};

use crate::git_work_state_key::{git_work_state_folder_of, git_work_state_key_of};
use crate::reactive::{Effect, use_store};
use crate::window::{Answer, HooksWindow, WindowFocus};

/// A checkout is read at most this often, so an agent that writes files does not run git on every burst.
const MIN_READ_GAP_MS: f64 = 3_000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct GitWorkStateRequest {
    /// `None` for a task that works in the project's own folder.
    pub worktree_path: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    pub cut_from_branch: Option<String>,
    pub pushed_branch: Option<String>,
    pub pr_merged: bool,
    /// The head of the linked pull request: a fork's work that is pushed, and where a push goes.
    pub pr_head: Option<GitWorkPrHead>,
    /// The agent whose turn may have ended with a commit or a push.
    pub session_id: Option<String>,
    /// Whether the checkout is on an SSH host. Its folder cannot be watched from here.
    pub on_host: bool,
}

/// What this module asks of the main process.
pub trait GitWorkWindow: HooksWindow + WindowFocus {
    /// `git.workState`. The call asks, not the first poll. `None` when git could not say.
    fn work_state(&self, input: &GitWorkStateInput) -> Answer<Option<GitWorkState>>;
    /// `git.subscribeDiff`: has the folder watched.
    fn subscribe_diff(&self, folder: &str);
    /// `git.unsubscribeDiff`
    fn unsubscribe_diff(&self, folder: &str);
    /// `git.onDiffChanged`: calls `run` with the folder in which a file changed, until what comes back is dropped.
    fn on_diff_changed(&self, run: Box<dyn Fn(&str)>) -> Subscription;
}

type Redraw = Rc<dyn Fn()>;

struct Entry {
    key: String,
    request: GitWorkStateRequest,
    state: RefCell<Option<GitWorkState>>,
    /// Those who show it, by a number of their own.
    listeners: RefCell<Vec<(u64, Redraw)>>,
    is_reading: Cell<bool>,
    /// The number of the newest read. The answer of an older one does not count.
    generation: Cell<u64>,
    /// Whether another read was asked for while one ran.
    is_queued: Cell<bool>,
    last_read_at: Cell<f64>,
    timer: Cell<Option<TimerId>>,
    watching: RefCell<Vec<Subscription>>,
}

struct Inner {
    window: Rc<dyn GitWorkWindow>,
    timers: Rc<dyn Timers>,
    entries: RefCell<IndexMap<String, Rc<Entry>>>,
    last_listener: Cell<u64>,
}

/// Every checkout that shows in this window. The root makes one and gives it as a context. A clone is the same one.
#[derive(Clone)]
pub struct GitWorkStates(Rc<Inner>);

impl GitWorkStates {
    #[must_use]
    pub fn new(window: Rc<dyn GitWorkWindow>, timers: Rc<dyn Timers>) -> Self {
        Self(Rc::new(Inner {
            window,
            timers,
            entries: RefCell::default(),
            last_listener: Cell::default(),
        }))
    }

    /// Reads every checkout in this folder that shows again, at once: something the app did just changed it.
    pub fn refresh(&self, folder: &str) {
        let entries: Vec<Rc<Entry>> = self.0.entries.borrow().values().cloned().collect();
        for entry in entries {
            if !entry.listeners.borrow().is_empty()
                && git_work_state_folder_of(&entry.request) == folder
            {
                self.read(&entry, true);
            }
        }
    }

    /// The entry of a request, a new one when nobody asked for it yet. A new one starts with what another entry
    /// of the folder shows, so a badge does not go blank when something is pushed or merged.
    fn entry_of(&self, request: &GitWorkStateRequest, key: String) -> Rc<Entry> {
        let mut entries = self.0.entries.borrow_mut();
        if let Some(known) = entries.get(&key) {
            return Rc::clone(known);
        }
        let folder = git_work_state_folder_of(request);
        let shown = entries.values().find_map(|entry| {
            let is_same = git_work_state_folder_of(&entry.request) == folder;
            is_same.then(|| entry.state.borrow().clone()).flatten()
        });
        let entry = Rc::new(Entry {
            key: key.clone(),
            request: request.clone(),
            state: RefCell::new(shown),
            listeners: RefCell::default(),
            is_reading: Cell::default(),
            generation: Cell::default(),
            is_queued: Cell::default(),
            last_read_at: Cell::new(f64::NEG_INFINITY),
            timer: Cell::default(),
            watching: RefCell::default(),
        });
        entries.insert(key, Rc::clone(&entry));
        entry
    }

    /// Reads soon, and not before the gap since the last read is over.
    fn schedule(&self, entry: &Rc<Entry>) {
        if entry.timer.get().is_some() || entry.listeners.borrow().is_empty() {
            return;
        }
        let timers = &self.0.timers;
        let wait = (entry.last_read_at.get() + MIN_READ_GAP_MS - timers.now()).max(0.0);
        let (this, reads) = (self.clone(), Rc::clone(entry));
        let run = Box::new(move || {
            reads.timer.set(None);
            this.read(&reads, false);
        });
        entry.timer.set(Some(timers.set_timeout(wait, run)));
    }

    /// With `now` it reads beside a read that runs, whose answer may be from before what just happened.
    fn read(&self, entry: &Rc<Entry>, now: bool) {
        if entry.is_reading.get() && !now {
            entry.is_queued.set(true);
            return;
        }
        entry.is_reading.set(true);
        entry.is_queued.set(false);
        let generation = entry.generation.get() + 1;
        entry.generation.set(generation);
        entry.last_read_at.set(self.0.timers.now());
        let request = entry.request.clone();
        let answer = self.0.window.work_state(&GitWorkStateInput {
            worktree_path: request.worktree_path,
            project_path: request.project_path,
            base_branch: request.base_branch,
            cut_from_branch: Some(request.cut_from_branch),
            pushed_branch: Some(request.pushed_branch),
            pr_merged: Some(request.pr_merged),
            pr_head: Some(request.pr_head),
        });
        let (this, entry) = (self.clone(), Rc::clone(entry));
        self.0.window.spawn(Box::pin(async move {
            let answer = answer.await;
            if generation != entry.generation.get() {
                return;
            }
            // A host that did not answer keeps what shows. It does not read as clean.
            if let Ok(state) = answer {
                entry.state.replace(state);
                let listeners = entry.listeners.borrow().clone();
                listeners.into_iter().for_each(|(_, redraw)| redraw());
            }
            entry.is_reading.set(false);
            if entry.is_queued.replace(false) {
                this.schedule(&entry);
            }
        }));
    }

    /// Watches the checkout for one place that shows it, until what comes back is dropped.
    fn show(&self, entry: &Rc<Entry>, redraw: Redraw) -> Subscription {
        let inner = &self.0;
        // Its last place may have gone since this one was drawn.
        inner
            .entries
            .borrow_mut()
            .insert(entry.key.clone(), Rc::clone(entry));
        let id = inner.last_listener.get() + 1;
        inner.last_listener.set(id);
        let is_first = entry.listeners.borrow().is_empty();
        entry.listeners.borrow_mut().push((id, redraw));
        if is_first {
            self.watch(entry);
        }
        self.schedule(entry);
        let (this, entry) = (self.clone(), Rc::clone(entry));
        Subscription::new(move || {
            entry
                .listeners
                .borrow_mut()
                .retain(|(known, _)| *known != id);
            if entry.listeners.borrow().is_empty() {
                this.unwatch(&entry);
            }
        })
    }

    fn watch(&self, entry: &Rc<Entry>) {
        let window = &self.0.window;
        let folder = git_work_state_folder_of(&entry.request).to_owned();
        let mut watching = Vec::new();
        if !entry.request.on_host {
            window.subscribe_diff(&folder);
        }
        let (this, changes, watched) = (self.clone(), Rc::downgrade(entry), folder.clone());
        watching.push(window.on_diff_changed(Box::new(move |changed| {
            if let Some(entry) = changes.upgrade().filter(|_| changed == watched) {
                this.schedule(&entry);
            }
        })));
        // A push or a fetch in another program changes no file that is watched.
        let (this, returns) = (self.clone(), Rc::downgrade(entry));
        watching.push(window.on_focus(Box::new(move || {
            if let Some(entry) = returns.upgrade() {
                this.schedule(&entry);
            }
        })));
        if !entry.request.on_host {
            let window = Rc::clone(window);
            watching.push(Subscription::new(move || window.unsubscribe_diff(&folder)));
        }
        entry.watching.replace(watching);
    }

    fn unwatch(&self, entry: &Rc<Entry>) {
        drop(entry.watching.take());
        if let Some(timer) = entry.timer.take() {
            self.0.timers.clear_timeout(timer);
        }
        self.0.entries.borrow_mut().shift_remove(&entry.key);
    }
}

/// Whether the agent of the checkout works.
#[must_use]
pub fn is_working(state: &SessionState, request: Option<&GitWorkStateRequest>) -> bool {
    let session_id = request.and_then(|request| request.session_id.as_ref());
    session_id.is_some_and(|id| is_active(state.session_activity.get(id).copied()))
}

/// Two are the same when they are the same one.
#[derive(Clone)]
struct SameEntry(Rc<Entry>);

impl PartialEq for SameEntry {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// One place that shows a checkout's state.
pub struct GitWorkBadge {
    states: GitWorkStates,
    redraw: Redraw,
    entry: RefCell<Option<SameEntry>>,
    shown: RefCell<Option<GitWorkState>>,
    watching: Effect<Option<SameEntry>>,
    turn_end: Effect<(Option<SameEntry>, bool)>,
}

impl GitWorkBadge {
    #[must_use]
    pub fn new(states: GitWorkStates, redraw: Rc<dyn Fn()>) -> Self {
        Self {
            states,
            redraw,
            entry: RefCell::default(),
            shown: RefCell::default(),
            watching: Effect::default(),
            turn_end: Effect::default(),
        }
    }

    /// What to show, without starting anything. No request shows nothing and watches nothing.
    pub fn draw(&self, request: Option<&GitWorkStateRequest>) -> Option<GitWorkState> {
        let entry = request.map(|request| {
            let key = git_work_state_key_of(request);
            let known = self.entry.borrow().clone();
            known
                .filter(|known| known.0.key == key)
                .unwrap_or_else(|| SameEntry(self.states.entry_of(request, key)))
        });
        let state = entry
            .as_ref()
            .and_then(|entry| entry.0.state.borrow().clone());
        self.entry.replace(entry);
        self.shown.replace(state.clone());
        state
    }

    /// Watches what was drawn. `is_working` says whether the agent in the checkout works: a turn that ended may
    /// have committed or pushed, and a push changes no file that is watched.
    pub fn after_draw(&self, is_working: bool) {
        let entry = self.entry.borrow().clone();
        self.watching.update(entry.clone(), |entry| {
            let entry = &entry.as_ref()?.0;
            let watching = self.states.show(entry, Rc::clone(&self.redraw));
            // An answer may have come between the drawing and now.
            if *entry.state.borrow() != *self.shown.borrow() {
                (self.redraw)();
            }
            Some(watching)
        });
        self.turn_end
            .update((entry, is_working), |(entry, is_working)| {
                if let Some(entry) = entry.as_ref().filter(|_| !is_working) {
                    self.states.schedule(&entry.0);
                }
                None
            });
    }
}

/// The git state of a checkout: `useGitWorkState`. `None` while it is not known, without a request, and when git
/// could not say. `enabled` is whether this place is on screen.
///
/// It is read again after a file change in the folder, at the end of the agent's turn, and when the window gets
/// the focus.
#[must_use]
pub fn use_git_work_state(
    sessions: &Store<SessionState>,
    request: Option<GitWorkStateRequest>,
    enabled: bool,
) -> Option<GitWorkState> {
    let states = use_context::<GitWorkStates>();
    let badge = use_hook(|| {
        let redraw = schedule_update();
        Rc::new(GitWorkBadge::new(states, Rc::new(move || redraw())))
    });
    let request = request.filter(|_| enabled);
    let asked = request.clone();
    let is_working = use_store(sessions, move |state| is_working(state, asked.as_ref()));
    let state = badge.draw(request.as_ref());
    use_effect_each_drawing(move || badge.after_draw(is_working));
    state
}
