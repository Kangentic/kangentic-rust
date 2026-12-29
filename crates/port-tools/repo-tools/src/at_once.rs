//! Work on all processors.

use std::thread;

/// Does the same for each part of a list on all processors, and gives the answers in the order of the list.
pub fn at_once<'list, One: Sync, Answer: Send>(
    list: &'list [One],
    work: impl Fn(&'list [One]) -> Answer + Sync,
) -> Vec<Answer> {
    let threads = thread::available_parallelism().map_or(4, usize::from);
    let work = &work;
    thread::scope(|scope| {
        let parts = list.chunks(list.len().div_ceil(threads).max(1));
        let running: Vec<_> = parts.map(|part| scope.spawn(move || work(part))).collect();
        let answers = running.into_iter().map(thread::ScopedJoinHandle::join);
        answers
            .map(|answer| answer.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    })
}
