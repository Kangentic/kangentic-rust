//! Writes each panic down, on whatever thread it is and whether or not something catches it.

use std::collections::HashMap;
use std::panic::{PanicHookInfo, set_hook, take_hook};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;

use uuid::Uuid;

use crate::modules::stack_here;
use crate::place::Place;
use crate::record::{Build, Kind, ProgramName, Record};
use crate::repeats::Repeats;
use crate::spool::Spool;

/// So many kinds of panics of one run are written down. The rest is counted together.
const MOST_KINDS: usize = 30;
/// Rust panics here once more when a panic cannot be caught, such as one inside another one. Then it ends the program.
const CANNOT_UNWIND: &str = "library/core/src/panicking.rs";

/// Hears every panic of this process. A clone is the same one.
#[derive(Clone)]
pub struct Hook(Arc<Inner>);

struct Inner {
    program: ProgramName,
    build: Build,
    spool: Spool,
    seen: Mutex<HashMap<Option<Place>, Again>>,
    told: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

/// The record of one failure for the times after its first.
struct Again {
    count: Record,
    repeats: Repeats,
}

impl Hook {
    /// Hears every panic from now on, and lets the hook from before hear it too. Call it before anything else.
    #[must_use]
    pub fn install(program: ProgramName, build: Build, spool: Spool) -> Self {
        let hook = Self::new(program, build, spool);
        hook.listen();
        hook
    }

    /// As in [`Self::install`].
    pub fn listen(&self) {
        let (own, previous) = (self.clone(), take_hook());
        set_hook(Box::new(move |panic| {
            own.panicked(panic);
            previous(panic);
        }));
    }

    pub(crate) fn new(program: ProgramName, build: Build, spool: Spool) -> Self {
        Self(Arc::new(Inner {
            program,
            build,
            spool,
            seen: Mutex::default(),
            told: OnceLock::new(),
        }))
    }

    /// Calls this after each new record. It runs on the thread that panicked, so it only wakes somebody. Only the first
    /// one that is given counts.
    pub fn tell(&self, told: impl Fn() + Send + Sync + 'static) {
        let _ = self.0.told.set(Box::new(told));
    }

    /// Writes this panic down. For a program with a hook of its own, which [`Self::install`] leaves alone.
    pub fn panicked(&self, panic: &PanicHookInfo<'_>) {
        let place = panic.location().map(Place::of);
        let is_the_end = place
            .as_ref()
            .is_some_and(|place| place.file == CANNOT_UNWIND);
        if is_the_end && self.0.spool.ended_by_panic(std::process::id()) {
            return;
        }
        self.happened(place);
    }

    fn seen(&self) -> MutexGuard<'_, HashMap<Option<Place>, Again>> {
        self.0.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn happened(&self, place: Option<Place>) {
        let Inner { spool, told, .. } = &*self.0;
        // Another thread that panics now waits for this one. The same thread cannot come here twice, because Rust ends a
        // program that panics inside its hook.
        let mut seen = self.seen();
        let is_known = seen.contains_key(&place);
        let is_too_many = !is_known && seen.len() >= MOST_KINDS;
        let key = place.clone().filter(|_| !is_too_many);
        if let Some(again) = seen.get_mut(&key) {
            if let Some(count) = again.repeats.again() {
                again.write(spool, count);
            }
            return;
        }
        let record = self.record(place, is_too_many.then_some(Kind::TooMany));
        // report-ok: this is the report, and there is nowhere else to say that the disk refused it or that enough wait.
        let _ = spool.keep(&record);
        let mut count = record;
        count.id = Uuid::new_v4();
        let repeats = Repeats::default();
        seen.insert(key, Again { count, repeats });
        drop(seen);
        if let Some(told) = told.get() {
            told();
        }
    }

    fn record(&self, place: Option<Place>, kind: Option<Kind>) -> Record {
        let kind = kind.unwrap_or(Kind::Panic {
            place,
            ended_program: false,
        });
        let mut record = Record::new(self.0.program, self.0.build.clone(), kind);
        record.thread = thread::current().name().map(str::to_owned);
        (record.frames, record.modules) = stack_here();
        record
    }

    /// Writes the last counts. For a program that ends in order.
    pub fn end(&self) {
        for again in self.seen().values_mut() {
            if let Some(count) = again.repeats.last() {
                again.write(&self.0.spool, count);
            }
        }
    }
}

impl Again {
    fn write(&mut self, spool: &Spool, count: u64) {
        self.count.count = count;
        // report-ok: as above.
        let _ = spool.keep_count(&self.count);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::spool::Kept;

    fn hook() -> (tempfile::TempDir, Hook) {
        let folder = tempfile::tempdir().unwrap();
        let build = Build {
            version: "0.74.0".to_owned(),
            commit: Some("abc".to_owned()),
        };
        let hook = Hook::new(
            ProgramName::SearchWorker,
            build,
            Spool::in_data_folder(folder.path()),
        );
        (folder, hook)
    }

    fn place(line: u32) -> Option<Place> {
        Some(Place {
            file: "crates/main/core/src/lib.rs".to_owned(),
            line,
            column: 1,
        })
    }

    #[test]
    fn one_failure_a_thousand_times_is_one_record_and_a_count() {
        let (_folder, hook) = hook();
        let told = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&told);
        hook.tell(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        for _ in 0..1000 {
            hook.happened(place(1));
        }
        hook.end();
        let (counts, firsts): (Vec<Kept>, Vec<Kept>) = hook
            .0
            .spool
            .waiting()
            .into_iter()
            .partition(|kept| kept.is_count);
        assert_eq!((counts.len(), firsts.len()), (1, 1));
        assert_eq!((counts[0].record.count, firsts[0].record.count), (999, 1));
        assert_eq!(counts[0].record.kind, firsts[0].record.kind);
        assert_eq!(told.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_program_that_is_killed_leaves_a_count_that_is_nearly_right() {
        let (_folder, hook) = hook();
        for _ in 0..1000 {
            hook.happened(place(1));
        }
        let waiting = hook.0.spool.waiting();
        let count = waiting.iter().find(|kept| kept.is_count).unwrap();
        assert!(
            (512..1000).contains(&count.record.count),
            "{}",
            count.record.count
        );
    }

    #[test]
    fn many_threads_that_fail_at_once_are_one_record_and_a_count() {
        const THREADS: u64 = 8;
        const TIMES: u64 = 50;
        let (_folder, hook) = hook();
        let told = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&told);
        hook.tell(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        thread::scope(|all| {
            for _ in 0..THREADS {
                all.spawn(|| (0..TIMES).for_each(|_| hook.happened(place(1))));
            }
        });
        hook.end();
        let mut counts: Vec<_> = hook
            .0
            .spool
            .waiting()
            .iter()
            .map(|kept| (kept.is_count, kept.record.count))
            .collect();
        counts.sort_unstable();
        assert_eq!(counts, [(false, 1), (true, THREADS * TIMES - 1)]);
        assert_eq!(told.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn more_kinds_than_that_are_counted_together() {
        let (_folder, hook) = hook();
        for line in 0..50 {
            hook.happened(place(line));
        }
        hook.end();
        let waiting = hook.0.spool.waiting();
        let rest: Vec<_> = waiting
            .iter()
            .filter(|kept| kept.record.kind == Kind::TooMany)
            .collect();
        assert_eq!(rest.len(), 2);
        let counts = [rest[0], rest[1]].map(|kept| (kept.is_count, kept.record.count));
        assert!(
            counts.contains(&(false, 1)) && counts.contains(&(true, 19)),
            "{counts:?}"
        );
        assert_eq!(
            waiting.iter().filter(|kept| !kept.is_count).count(),
            MOST_KINDS + 1
        );
    }

    #[test]
    fn a_record_says_where_and_with_which_stack() {
        let (_folder, hook) = hook();
        let worker = thread::Builder::new().name("desk".to_owned());
        let own = hook.clone();
        worker
            .spawn(move || own.happened(place(7)))
            .unwrap()
            .join()
            .unwrap();
        let kept = hook.0.spool.waiting().remove(0).record;
        assert_eq!(kept.thread.as_deref(), Some("desk"));
        assert_eq!(kept.program, ProgramName::SearchWorker);
        assert_eq!(
            kept.kind,
            Kind::Panic {
                place: place(7),
                ended_program: false
            }
        );
        assert!(kept.frames.len() > 3, "{:?}", kept.frames);
    }
}
