//! Puts the callers in line.

use std::collections::HashSet;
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
    /// By whether it stops anything: a request that only asks never joins one that kills.
    pending: IndexMap<bool, PendingBatch>,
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
    stop_line: Mutex<()>,
}

/// Lets the next batch start, also when this one panicked.
struct Turn<'a> {
    line: &'a Mutex<Line>,
    batch_done: &'a Condvar,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(self.line).running = false;
        self.batch_done.notify_all();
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
        }
    }

    /// Reaps, alone or with the others in line. The answer has only the caller's own tasks in it.
    pub fn request(&self, request: TaggedReapRequest) -> TaggedReapResult {
        let answer = self.line_up(request);
        let mut line = lock(&self.line);
        loop {
            match answer.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => return never_answered(),
                Err(TryRecvError::Empty) => {}
            }
            if !line.running
                && let Some((_, batch)) = line.pending.shift_remove_index(0)
            {
                line.running = true;
                drop(line);
                self.run(batch);
                line = lock(&self.line);
                continue;
            }
            line = self.batch_done.wait(line).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn line_up(&self, request: TaggedReapRequest) -> Receiver<TaggedReapResult> {
        let (sender, answer) = channel();
        let waiter = Waiter {
            task_ids: request.tasks.iter().map(|task| task.task_id.clone()).collect(),
            answer: sender,
        };
        let mut line = lock(&self.line);
        if let Some(batch) = line.pending.get_mut(&request.stop) {
            batch.request.tasks.extend(request.tasks);
            batch.waiters.push(waiter);
        } else {
            let batch = PendingBatch {
                waiters: vec![waiter],
                request,
            };
            line.pending.insert(batch.request.stop, batch);
        }
        answer
    }

    fn run(&self, batch: PendingBatch) {
        // Goes after the batch, whose waiters read a lost answer once they wake.
        let _turn = Turn {
            line: &self.line,
            batch_done: &self.batch_done,
        };
        let PendingBatch { request, waiters } = batch;
        self.announce(ReapQueue::Reap);
        let result = reap_tagged_once(&request, &self.reader, &self.surroundings);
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
        let _turn = lock(&self.stop_line);
        self.announce(ReapQueue::Stop);
        stop_process_tree(request, &self.reader, &self.surroundings)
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

/// The batch ended without an answer, which only a panic does.
fn never_answered() -> TaggedReapResult {
    TaggedReapResult {
        failure_reason: Some("the reap ended early".to_owned()),
        failure_code: Some(ReapFailureCode::ReapError),
        ..TaggedReapResult::default()
    }
}
