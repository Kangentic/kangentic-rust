//! What a card shows while its agent starts: "Creating worktree...", "Starting agent...".

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::Timers;

use crate::main_thread::Listening;

/// A label nobody renewed for this long is of a start that was lost.
pub const SPAWN_PROGRESS_TTL_MS: f64 = 120_000.0;

/// How long a check for an out-of-date branch is waited for.
const STALE_PROBE_HORIZON_MS: f64 = 60_000.0;

macro_rules! phases {
    ($($phase:ident = $name:literal => $label:literal,)*) => {
        /// A step of an agent's start.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum SpawnPhase { $($phase),* }

        impl SpawnPhase {
            pub const ALL: &[Self] = &[$(Self::$phase),*];

            /// Its name in the original.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$phase => $name),* }
            }

            /// `phaseLabel`: what the card shows.
            #[must_use]
            pub const fn label(self) -> &'static str {
                match self { $(Self::$phase => $label),* }
            }
        }
    };
}

phases! {
    Resuming = "resuming" => "Resuming session...",
    Fetching = "fetching" => "Fetching latest...",
    CreatingWorktree = "creating-worktree" => "Creating worktree...",
    InitScript = "init-script" => "Running setup script...",
    SwitchingBranch = "switching-branch" => "Switching branch...",
    StartingAgent = "starting-agent" => "Starting agent...",
    PackagingHandoff = "packaging-handoff" => "Packaging handoff context...",
    DetectingAgent = "detecting-agent" => "Detecting agent...",
    SwitchingModel = "switching-model" => "Switching model...",
    SwitchingAgent = "switching-agent" => "Switching agent...",
    SwitchingAccount = "switching-account" => "Switching account...",
    ApplyingSettings = "applying-settings" => "Applying new settings...",
    NewSession = "new-session" => "Starting new session...",
    ResendingCommand = "resending-command" => "Re-sending command...",
    QueuingForColumn = "queuing-for-column" => "Queued...",
}

/// The label of a phase by its name. A text that names none is a label itself.
fn label_of(phase: &str) -> &str {
    let known = SpawnPhase::ALL.iter().find(|known| known.as_str() == phase);
    known.map_or(phase, |known| known.label())
}

/// The git work that others wait for, as the card names it. `label` is the job's, such as
/// `create-worktree:1a2b3c4d`.
fn describe_git_job(label: &str) -> &'static str {
    match label.split(':').next().unwrap_or_default() {
        "remove-worktree"
        | "cleanup-worktree"
        | "retry-remove-worktree"
        | "transition-cleanup"
        | "stale-cleanup"
        | "project-delete-worktree"
        | "mcp-worktree" => "Removing worktree",
        "create-worktree" | "transition-ensure" => "Creating worktree",
        "checkout-branch" => "Switching branch",
        "rename-branch" => "Renaming branch",
        "update-from-base" => "Updating from base",
        "background-prune" => "Pruning worktrees",
        _ => "Git operation",
    }
}

/// Which start a label belongs to. `None` for one that anybody may clear.
type Owner = Option<u64>;

struct InFlight {
    label: String,
    updated_at: f64,
    owner: Owner,
}

struct PendingNote {
    note: String,
    generation: u64,
    stored_at: f64,
}

struct Generation {
    value: u64,
    touched_at: f64,
}

#[derive(Default)]
struct Progress {
    in_flight: IndexMap<String, InFlight>,
    /// What a label says after it: that the branch is behind its base.
    stale_notes: HashMap<String, String>,
    /// Notes that came before the start had a label.
    pending_notes: HashMap<String, PendingNote>,
    /// How often a task's label was cleared, so that a note of an earlier start is told apart.
    generations: HashMap<String, Generation>,
}

impl Progress {
    fn generation(&self, task_id: &str) -> u64 {
        self.generations.get(task_id).map_or(0, |entry| entry.value)
    }

    fn decorated(&self, task_id: &str, label: &str) -> String {
        match self
            .stale_notes
            .get(task_id)
            .filter(|note| !note.is_empty())
        {
            Some(note) => format!("{label} ({note})"),
            None => label.to_owned(),
        }
    }
}

type Transition = dyn Fn(&str, bool);
type Change = dyn Fn(&str, Option<&str>);
/// Told a task, and whether its start has just begun.
pub type TransitionListener = Rc<Transition>;
/// Told a task and its label. `None` when the start is over.
pub type ChangeListener = Rc<Change>;

struct Listeners<Listener: ?Sized>(RefCell<IndexMap<u64, Rc<Listener>>>);

impl<Listener: ?Sized> Default for Listeners<Listener> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

impl<Listener: ?Sized> Listeners<Listener> {
    /// Tells them one after the other. One that comes meanwhile is told too, and one that goes is not.
    fn tell(&self, tell: impl Fn(&Listener)) {
        let mut told = 0;
        loop {
            let next = {
                let listeners = self.0.borrow();
                let mut later = listeners.iter().filter(|(number, _)| **number > told);
                later
                    .next()
                    .map(|(number, listener)| (*number, Rc::clone(listener)))
            };
            let Some((number, listener)) = next else {
                return;
            };
            told = number;
            tell(&listener);
        }
    }
}

struct Subscription<Listener: ?Sized> {
    listeners: Rc<Listeners<Listener>>,
    number: u64,
}

impl<Listener: ?Sized> Drop for Subscription<Listener> {
    fn drop(&mut self) {
        let removed = self.listeners.0.borrow_mut().shift_remove(&self.number);
        // Dropped only now, because a listener can hold another subscription.
        drop(removed);
    }
}

/// The git job a start waits behind.
#[derive(Debug, Clone, Copy)]
pub struct RunningJob<'a> {
    pub label: &'a str,
    pub elapsed: Duration,
}

/// The labels of every start that runs.
pub struct SpawnProgress {
    timers: Rc<Timers>,
    /// Sends `task:spawnProgress` to the main window.
    send: ChangeListener,
    progress: RefCell<Progress>,
    given_so_far: Cell<u64>,
    transitions: Rc<Listeners<Transition>>,
    changes: Rc<Listeners<Change>>,
}

impl SpawnProgress {
    #[must_use]
    pub fn new(timers: Rc<Timers>, send: ChangeListener) -> Rc<Self> {
        Rc::new(Self {
            timers,
            send,
            progress: RefCell::default(),
            given_so_far: Cell::new(0),
            transitions: Rc::default(),
            changes: Rc::default(),
        })
    }

    fn next_number(&self) -> u64 {
        let number = self.given_so_far.get() + 1;
        self.given_so_far.set(number);
        number
    }

    /// Told when a task's start begins and ends, until the answer is dropped.
    #[must_use]
    pub fn on_transition(&self, listener: TransitionListener) -> Listening {
        self.subscribe(&self.transitions, listener)
    }

    /// Told of every label, until the answer is dropped.
    #[must_use]
    pub fn on_change(&self, listener: ChangeListener) -> Listening {
        self.subscribe(&self.changes, listener)
    }

    fn subscribe<Listener: ?Sized + 'static>(
        &self,
        listeners: &Rc<Listeners<Listener>>,
        listener: Rc<Listener>,
    ) -> Listening {
        let number = self.next_number();
        listeners.0.borrow_mut().insert(number, listener);
        Box::new(Subscription {
            listeners: Rc::clone(listeners),
            number,
        })
    }

    /// Before a check for an out-of-date branch. Its answer goes to [`set_stale_note`](Self::set_stale_note).
    #[must_use]
    pub fn begin_stale_probe(&self, task_id: &str) -> u64 {
        self.touch_stale_probe(task_id);
        self.progress.borrow().generation(task_id)
    }

    /// While a check goes on.
    pub fn touch_stale_probe(&self, task_id: &str) {
        let now = self.timers.now_ms();
        if let Some(entry) = self.progress.borrow_mut().generations.get_mut(task_id) {
            entry.touched_at = now;
        }
    }

    fn push(&self, task_id: &str, label: Option<&str>, owner: Owner) {
        let now = self.timers.now_ms();
        let was_tracked = {
            let mut progress = self.progress.borrow_mut();
            let was_tracked = progress.in_flight.contains_key(task_id);
            if let Some(label) = label {
                if let Some(pending) = progress.pending_notes.remove(task_id)
                    && pending.generation == progress.generation(task_id)
                {
                    progress
                        .stale_notes
                        .insert(task_id.to_owned(), pending.note);
                }
                let entry = InFlight {
                    label: label.to_owned(),
                    updated_at: now,
                    owner,
                };
                progress.in_flight.insert(task_id.to_owned(), entry);
            } else {
                progress.in_flight.shift_remove(task_id);
                progress.stale_notes.remove(task_id);
                progress.pending_notes.remove(task_id);
                let cleared = Generation {
                    value: progress.generation(task_id) + 1,
                    touched_at: now,
                };
                progress.generations.insert(task_id.to_owned(), cleared);
            }
            was_tracked
        };
        let is_tracked = label.is_some();
        if was_tracked != is_tracked {
            self.transitions
                .tell(|listener| listener(task_id, is_tracked));
        }
        // Only now, because a listener can change the note.
        let decorated = label.map(|label| self.progress.borrow().decorated(task_id, label));
        self.changes
            .tell(|listener| listener(task_id, decorated.as_deref()));
        (self.send)(task_id, decorated.as_deref());
    }

    /// `getInFlightSpawnProgress`: the label of every task whose agent starts. It drops the lost ones.
    #[must_use]
    pub fn in_flight(&self) -> IndexMap<String, String> {
        let now = self.timers.now_ms();
        let progress = &mut *self.progress.borrow_mut();
        let stale_notes = &mut progress.stale_notes;
        progress.in_flight.retain(|task_id, entry| {
            let is_lost = now - entry.updated_at > SPAWN_PROGRESS_TTL_MS;
            if is_lost {
                stale_notes.remove(task_id);
            }
            !is_lost
        });
        let labels = progress.in_flight.iter();
        let labels = labels
            .map(|(task_id, entry)| (task_id.clone(), progress.decorated(task_id, &entry.label)))
            .collect();
        progress
            .generations
            .retain(|_, entry| now - entry.touched_at <= STALE_PROBE_HORIZON_MS);
        progress
            .pending_notes
            .retain(|_, pending| now - pending.stored_at <= STALE_PROBE_HORIZON_MS);
        labels
    }

    /// Adds to a start's label that its branch is behind. `generation` is what
    /// [`begin_stale_probe`](Self::begin_stale_probe) gave. A note of an earlier start is dropped, and one that
    /// comes before the first label waits for it.
    pub fn set_stale_note(&self, task_id: &str, note: &str, generation: Option<u64>) {
        let shown = {
            let mut progress = self.progress.borrow_mut();
            if generation.is_some_and(|generation| generation != progress.generation(task_id)) {
                return;
            }
            let shown = progress
                .in_flight
                .get(task_id)
                .map(|entry| (entry.label.clone(), entry.owner));
            if shown.is_some() {
                progress
                    .stale_notes
                    .insert(task_id.to_owned(), note.to_owned());
            } else if let Some(generation) = generation {
                let pending = PendingNote {
                    note: note.to_owned(),
                    generation,
                    stored_at: self.timers.now_ms(),
                };
                progress.pending_notes.insert(task_id.to_owned(), pending);
            }
            shown
        };
        if let Some((label, owner)) = shown {
            self.push(task_id, Some(&label), owner);
        }
    }

    pub fn emit(&self, task_id: &str, phase: SpawnPhase) {
        self.push(task_id, Some(phase.label()), None);
    }

    /// The start waits for its turn at git.
    pub fn emit_waiting(&self, task_id: &str, jobs_ahead: usize, running: Option<RunningJob<'_>>) {
        let label = match running {
            Some(job) => {
                let seconds = (job.elapsed.as_millis() + 500) / 1000;
                format!("{} (waiting {seconds}s)", describe_git_job(job.label))
            }
            None if jobs_ahead > 0 => format!("Waiting ({jobs_ahead} ahead)"),
            None => "Waiting...".to_owned(),
        };
        self.push(task_id, Some(&label), None);
    }

    /// `createProgressCallback`: shows a phase by its name, or any other text as it is.
    #[must_use]
    pub fn callback(self: &Rc<Self>, task_id: &str) -> Rc<dyn Fn(&str)> {
        self.callback_for(task_id, None)
    }

    fn callback_for(self: &Rc<Self>, task_id: &str, owner: Owner) -> Rc<dyn Fn(&str)> {
        let (this, task_id) = (Rc::clone(self), task_id.to_owned());
        Rc::new(move |phase| this.push(&task_id, Some(label_of(phase)), owner))
    }

    pub fn clear(&self, task_id: &str) {
        self.push(task_id, None, None);
    }

    /// `claimSpawnProgress`: labels that only their own start clears.
    #[must_use]
    pub fn claim(self: &Rc<Self>, task_id: &str) -> SpawnProgressClaim {
        let owner = self.next_number();
        SpawnProgressClaim {
            on_progress: self.callback_for(task_id, Some(owner)),
            progress: Rc::clone(self),
            task_id: task_id.to_owned(),
            owner,
        }
    }
}

pub struct SpawnProgressClaim {
    /// Shows a phase by its name, or any other text as it is.
    pub on_progress: Rc<dyn Fn(&str)>,
    progress: Rc<SpawnProgress>,
    task_id: String,
    owner: u64,
}

impl SpawnProgressClaim {
    /// Clears the label, unless another start has shown one since.
    pub fn release(&self) {
        let is_anothers = {
            let progress = self.progress.progress.borrow();
            let entry = progress.in_flight.get(&self.task_id);
            entry.is_some_and(|entry| entry.owner != Some(self.owner))
        };
        if !is_anothers {
            self.progress.clear(&self.task_id);
        }
    }
}
