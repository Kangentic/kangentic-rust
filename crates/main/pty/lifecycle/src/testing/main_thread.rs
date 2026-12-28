//! The app's main thread for a test: time, tasks, watches and disk that move only when the test says so.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Wake, Waker};

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;

use super::clock::ManualClock;
use super::disk::MemoryDisk;
use crate::main_thread::{MainThread, Tasks};
use crate::readers::file_watcher::{FileWatches, WatchEvent};

#[derive(Default)]
struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// Tasks, and work for another thread, that wait until the test runs them.
#[derive(Default)]
pub struct FakeTasks {
    tasks: RefCell<Vec<LocalBoxFuture<'static, ()>>>,
    jobs: RefCell<VecDeque<Job>>,
    woken: Arc<Woken>,
}

impl Tasks for FakeTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        self.tasks.borrow_mut().push(task);
        self.woken.0.store(true, Ordering::Relaxed);
    }

    fn off_main(&self, work: Job) {
        self.jobs.borrow_mut().push_back(work);
    }
}

impl FakeTasks {
    /// Lets every task go on until it waits for something. No work of another thread runs.
    pub fn run_tasks(&self) {
        let waker = Waker::from(self.woken.clone());
        while self.woken.0.swap(false, Ordering::Relaxed) {
            let mut running = self.tasks.take();
            running.retain_mut(|task| {
                task.as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            });
            // A task can have started others.
            let started = self.tasks.replace(running);
            self.tasks.borrow_mut().extend(started);
        }
    }

    /// Runs the oldest work that was handed to another thread. Whether there was one.
    pub fn run_job_only(&self) -> bool {
        let job = self.jobs.borrow_mut().pop_front();
        let is_job = job.is_some();
        if let Some(job) = job {
            job();
        }
        is_job
    }

    /// The same, and lets what waited for it go on.
    pub fn run_job(&self) -> bool {
        let is_job = self.run_job_only();
        self.run_tasks();
        is_job
    }

    pub fn settle(&self) {
        self.run_tasks();
        while self.run_job() {}
    }
}

type Listener = Rc<dyn Fn(WatchEvent)>;

/// Watches that tell only what the test makes them tell.
#[derive(Default)]
pub struct FakeWatches {
    /// What was watched, in order.
    pub paths: RefCell<Vec<String>>,
    pub closed: Rc<Cell<usize>>,
    /// The next watch fails, as one on a missing file does.
    pub refuse_next: Cell<bool>,
    listeners: RefCell<Vec<Listener>>,
}

struct Closing(Rc<Cell<usize>>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

impl FileWatches for FakeWatches {
    fn watch(&self, path: &str, listener: Box<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn Any>> {
        if self.refuse_next.take() {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.paths.borrow_mut().push(path.to_owned());
        self.listeners.borrow_mut().push(listener.into());
        Ok(Box::new(Closing(self.closed.clone())))
    }
}

impl FakeWatches {
    fn tell(&self, listener: Option<Listener>, event: WatchEvent) {
        if let Some(listener) = listener {
            listener(event);
        }
    }

    /// An event of the last watch, also when it was closed: the system can still have one under way.
    pub fn fire(&self, event: WatchEvent) {
        let last = self.listeners.borrow().last().cloned();
        self.tell(last, event);
    }

    /// An event of a watch that is not the last one, counted from 0.
    pub fn fire_earlier(&self, index: usize, event: WatchEvent) {
        let earlier = self.listeners.borrow()[index].clone();
        self.tell(Some(earlier), event);
    }

    pub fn fire_changed(&self, entry: &str, times: usize) {
        for _ in 0..times {
            self.fire(WatchEvent::Changed(Some(entry.to_owned())));
        }
    }

    /// An event of the last watch on this path.
    pub fn fire_at(&self, path: &str) {
        let index = self
            .paths
            .borrow()
            .iter()
            .rposition(|watched| watched == path);
        let listener = index.map(|index| self.listeners.borrow()[index].clone());
        assert!(listener.is_some(), "nothing watches {path}");
        self.tell(listener, WatchEvent::Changed(None));
    }
}

pub struct FakeMain {
    clock: Rc<ManualClock>,
    pub timers: Rc<Timers>,
    pub tasks: Rc<FakeTasks>,
    pub watches: Rc<FakeWatches>,
    pub disk: Arc<MemoryDisk>,
}

impl FakeMain {
    pub fn new() -> Self {
        Self::with_files(&[])
    }

    pub fn with_files(files: &[(&str, &str)]) -> Self {
        let files: BTreeMap<String, String> = files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        let (clock, timers) = ManualClock::with_timers_from(1_700_000_000_000);
        Self {
            clock,
            timers,
            tasks: Rc::default(),
            watches: Rc::default(),
            disk: Arc::new(MemoryDisk::new(&files)),
        }
    }

    pub fn main(&self) -> MainThread {
        MainThread {
            timers: self.timers.clone(),
            tasks: self.tasks.clone(),
            files: self.disk.clone(),
            watches: self.watches.clone(),
        }
    }

    pub fn now_ms(&self) -> f64 {
        self.timers.now_ms()
    }

    pub fn settle(&self) {
        self.tasks.settle();
    }

    /// One millisecond in which no work of another thread gets done.
    pub fn tick_without_disk(&self) {
        self.clock.advance(&self.timers, 1);
        self.tasks.run_tasks();
    }

    /// Lets the time pass, and every task go on as far as it can on the way.
    pub fn advance(&self, milliseconds: u64) {
        self.settle();
        for _ in 0..milliseconds {
            self.clock.advance(&self.timers, 1);
            self.settle();
        }
    }
}
