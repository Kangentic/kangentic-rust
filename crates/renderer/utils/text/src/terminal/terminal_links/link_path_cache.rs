//! Remembers which printed paths exist, so a row under the pointer asks the main process once at most.
//!
//! A terminal's path provider owns it, so it goes with the terminal.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::rc::{Rc, Weak};

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, try_join_all};
use indexmap::{IndexMap, IndexSet};
use kangentic_ui_utils_board::page::Spawn;

/// A file an agent just wrote becomes a link within seconds of being printed.
pub const MISSING_PATH_TTL_MS: f64 = 3_000.0;
/// A click asks main again, so an entry that outlives its file costs only that toast.
pub const EXISTING_PATH_TTL_MS: f64 = 60_000.0;
pub const MAX_CACHED_PATHS: usize = 512;

/// The main process could not say which paths exist. It reports why itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the main process did not say which paths exist")]
pub struct LookupFailed;

/// Which of the paths asked about exist, in their order.
pub type PathAnswers = LocalBoxFuture<'static, Result<Vec<bool>, LookupFailed>>;
type Lookup = Shared<LocalBoxFuture<'static, Result<(), LookupFailed>>>;

struct CacheEntry {
    exists: bool,
    expires_at: f64,
}

struct Known {
    /// The oldest first.
    entries: RefCell<IndexMap<String, CacheEntry>>,
    in_flight: RefCell<HashMap<String, Lookup>>,
    now: Box<dyn Fn() -> f64>,
}

impl Known {
    fn store(&self, path: String, exists: bool) {
        let mut entries = self.entries.borrow_mut();
        // The original makes room even when the path is there already, so a full cache then loses another one.
        if entries.len() >= MAX_CACHED_PATHS {
            entries.shift_remove_index(0);
        }
        let lifetime = if exists {
            EXISTING_PATH_TTL_MS
        } else {
            MISSING_PATH_TTL_MS
        };
        let expires_at = (self.now)() + lifetime;
        entries.insert(path, CacheEntry { exists, expires_at });
    }
}

pub struct LinkPathCache {
    known: Rc<Known>,
    ask_main: Box<dyn Fn(Vec<String>) -> PathAnswers>,
    spawn: Rc<dyn Spawn>,
}

impl LinkPathCache {
    /// `now` is the time in milliseconds since 1970. `spawn` ends a lookup that nobody waits for any more, so
    /// its answers are kept.
    pub fn new(
        ask_main: impl Fn(Vec<String>) -> PathAnswers + 'static,
        now: impl Fn() -> f64 + 'static,
        spawn: Rc<dyn Spawn>,
    ) -> Self {
        let known = Known {
            entries: RefCell::default(),
            in_flight: RefCell::default(),
            now: Box::new(now),
        };
        Self {
            known: Rc::new(known),
            ask_main: Box::new(ask_main),
            spawn,
        }
    }

    /// Whether the path exists, or `None` when nobody asked or the answer is too old.
    #[must_use]
    pub fn peek(&self, path: &str) -> Option<bool> {
        let mut entries = self.known.entries.borrow_mut();
        let entry = entries.get(path)?;
        if entry.expires_at <= (self.known.now)() {
            entries.shift_remove(path);
            return None;
        }
        Some(entry.exists)
    }

    /// Asks about every path with no answer in one call, which starts at once. A path another call is asking
    /// about is waited for.
    pub fn resolve(
        &self,
        paths: Vec<String>,
    ) -> impl Future<Output = Result<(), LookupFailed>> + use<> {
        let mut to_ask = Vec::new();
        let mut waits = Vec::new();
        // A row can print one path twice, and main answers for a set number of them.
        for path in paths.into_iter().collect::<IndexSet<String>>() {
            if self.peek(&path).is_some() {
                continue;
            }
            match self.known.in_flight.borrow().get(&path) {
                Some(wait) => waits.push(wait.clone()),
                None => to_ask.push(path),
            }
        }
        if !to_ask.is_empty() {
            waits.push(self.start(to_ask));
        }
        try_join_all(waits).map(|answered| answered.map(|_| ()))
    }

    fn start(&self, paths: Vec<String>) -> Lookup {
        let answers = (self.ask_main)(paths.clone());
        let known: Weak<Known> = Rc::downgrade(&self.known);
        let asked = paths.clone();
        let lookup = async move {
            let answers = answers.await;
            let Some(known) = known.upgrade() else {
                return answers.map(|_| ());
            };
            if let Ok(answers) = &answers {
                for (index, path) in asked.iter().enumerate() {
                    known.store(path.clone(), answers.get(index) == Some(&true));
                }
            }
            known
                .in_flight
                .borrow_mut()
                .retain(|path, _| !asked.contains(path));
            answers.map(|_| ())
        };
        let lookup = lookup.boxed_local().shared();
        let entries = paths.into_iter().map(|path| (path, lookup.clone()));
        self.known.in_flight.borrow_mut().extend(entries);
        self.spawn.spawn(lookup.clone().map(drop).boxed_local());
        lookup
    }
}
