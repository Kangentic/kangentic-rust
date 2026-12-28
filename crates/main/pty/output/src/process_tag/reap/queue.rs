//! Puts the callers in line.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;

use super::look::{TaskProbeRequest, TaskProbeResult, census_host_memory, probe_task_trees};
use super::once::{TaggedReapRequest, TaggedReapResult, reap_tagged_once};
use super::stop::{StopProcessRequest, StopProcessResult, stop_process_tree};
use super::{ReapFailureCode, ReapQueue, Surroundings};
use crate::process_tag::census::{HostMemoryCensus, HostMemoryCensusRequest};
use crate::process_tag::scan::{ProcessIdentity, ProcessReader};

/// One of the callers a batch answers.
#[derive(Debug)]
struct Waiter {
    task_ids: HashSet<String>,
    answer: Sender<TaggedReapResult>,
}

#[derive(Debug)]
struct PendingBatch {
    request: TaggedReapRequest,
    waiters: Vec<Waiter>,
}

#[derive(Debug, Default)]
struct Line {
    running: bool,
    /// By whether it stops anything. A request that only asks never joins one that kills.
    pending: IndexMap<bool, PendingBatch>,
}

impl Line {
    fn add(&mut self, request: TaggedReapRequest) -> Receiver<TaggedReapResult> {
        let (sender, answer) = channel();
        let waiter = Waiter {
            task_ids: request
                .tasks
                .iter()
                .map(|task| task.task_id.clone())
                .collect(),
            answer: sender,
        };
        if let Some(batch) = self.pending.get_mut(&request.stop) {
            batch.request.tasks.extend(request.tasks);
            batch.waiters.push(waiter);
        } else {
            let batch = PendingBatch {
                waiters: vec![waiter],
                request,
            };
            self.pending.insert(batch.request.stop, batch);
        }
        answer
    }
}

/// Numbers for the stops, because a lock alone does not let its callers in by the order they came.
#[derive(Debug, Default)]
struct StopLine {
    next_number: u64,
    served_number: u64,
}

/// Runs one reap at a time. Requests that come in meanwhile are done together afterwards.
///
/// Every call blocks until its answer is there. A stop has a line of its own, so it does not wait for a
/// reap, and a look waits for nothing.
#[derive(Debug)]
pub struct TaggedReaper<Reader, Around> {
    reader: Reader,
    surroundings: Around,
    line: Mutex<Line>,
    batch_done: Condvar,
    stop_line: Mutex<StopLine>,
    stop_done: Condvar,
}

/// Lets the next stop start, also when this one panicked.
struct StopTurn<'a> {
    line: &'a Mutex<StopLine>,
    done: &'a Condvar,
}

impl Drop for StopTurn<'_> {
    fn drop(&mut self) {
        lock(self.line).served_number += 1;
        self.done.notify_all();
    }
}

/// A panic in here leaves nothing half done, so the lock stays good.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<Reader: ProcessReader, Around: Surroundings> TaggedReaper<Reader, Around> {
    pub fn new(reader: Reader, surroundings: Around) -> Self {
        Self {
            reader,
            surroundings,
            line: Mutex::default(),
            batch_done: Condvar::new(),
            stop_line: Mutex::default(),
            stop_done: Condvar::new(),
        }
    }

    /// Reaps, alone or with the others in line. The answer has only the caller's own tasks in it.
    pub fn request(&self, request: TaggedReapRequest) -> TaggedReapResult {
        // Held from here to the start of the batch, so nobody joins the first batch of an idle reaper.
        let mut line = lock(&self.line);
        let answer = line.add(request);
        loop {
            match answer.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => return ended_early(),
                Err(TryRecvError::Empty) => {}
            }
            if !line.running
                && let Some((_, batch)) = line.pending.shift_remove_index(0)
            {
                line.running = true;
                drop(line);
                self.run(batch);
                line = lock(&self.line);
                line.running = false;
                self.batch_done.notify_all();
                continue;
            }
            line = self
                .batch_done
                .wait(line)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The batch can be another caller's. A panic in it must not end this thread, or its own batch would
    /// stay in line and stop processes whenever the next request comes.
    fn run(&self, batch: PendingBatch) {
        let PendingBatch { request, waiters } = batch;
        let reap = || {
            self.announce(ReapQueue::Reap);
            reap_tagged_once(&request, &self.reader, &self.surroundings)
        };
        let result = catch_unwind(AssertUnwindSafe(reap)).unwrap_or_else(|_| ended_early());
        for waiter in waiters {
            let own_entries = result.entries.iter();
            let own_entries = own_entries.filter(|entry| waiter.task_ids.contains(&entry.task_id));
            let answer = TaggedReapResult {
                entries: own_entries.cloned().collect(),
                ..result.clone()
            };
            // A caller that is gone needs no answer.
            let _ = waiter.answer.send(answer);
        }
    }

    /// Stops one process the user picked, after the stops ahead of it.
    pub fn stop(&self, request: &StopProcessRequest) -> StopProcessResult {
        let _turn = self.wait_for_stop_turn();
        self.announce(ReapQueue::Stop);
        stop_process_tree(request, &self.reader, &self.surroundings)
    }

    fn wait_for_stop_turn(&self) -> StopTurn<'_> {
        let mut line = lock(&self.stop_line);
        let number = line.next_number;
        line.next_number += 1;
        while line.served_number != number {
            line = self
                .stop_done
                .wait(line)
                .unwrap_or_else(PoisonError::into_inner);
        }
        StopTurn {
            line: &self.stop_line,
            done: &self.stop_done,
        }
    }

    /// How many callers are in line behind the one whose turn it is.
    pub fn waiting(&self, queue: ReapQueue) -> usize {
        match queue {
            ReapQueue::Reap => {
                let line = lock(&self.line);
                line.pending.values().map(|batch| batch.waiters.len()).sum()
            }
            ReapQueue::Stop => {
                let line = lock(&self.stop_line);
                let unfinished = line.next_number - line.served_number;
                usize::try_from(unfinished.saturating_sub(1)).unwrap_or(usize::MAX)
            }
        }
    }

    /// Whether each process still runs. `None` when nothing proves it either way.
    pub fn check_running(&self, identities: &[ProcessIdentity]) -> Vec<Option<bool>> {
        identities
            .iter()
            .map(|identity| self.reader.is_running(identity))
            .collect()
    }

    pub fn probe(&self, request: &TaskProbeRequest) -> TaskProbeResult {
        probe_task_trees(request, &self.reader, &self.surroundings)
    }

    pub fn census(&self, request: &HostMemoryCensusRequest) -> HostMemoryCensus {
        census_host_memory(request, &self.reader, &self.surroundings)
    }

    fn announce(&self, queue: ReapQueue) {
        self.surroundings.batch_started(queue);
    }
}

/// The answer of a batch that panicked.
fn ended_early() -> TaggedReapResult {
    TaggedReapResult {
        failure_reason: Some("the reap ended early".to_owned()),
        failure_code: Some(ReapFailureCode::ReapError),
        ..TaggedReapResult::default()
    }
}
