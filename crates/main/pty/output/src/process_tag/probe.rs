//! What a paused task still runs, and whether somebody uses it.

use std::collections::HashSet;

use super::plan::{ConnectionQuery, ProcessTable, ReapTaskScope, is_inside_directory};
use super::scan::{LocalConnectionRead, ScannedProcess, seeds_and_descendants};

/// The task's processes that work in its folders.
#[must_use]
pub fn running_in_task_folders<'a>(
    table: ProcessTable<'a>,
    protected: &HashSet<u32>,
    task_id: &str,
    scope: &ReapTaskScope,
    case_insensitive_paths: bool,
) -> Vec<&'a ScannedProcess> {
    let works_inside = |directory: &&str| {
        !directory.is_empty()
            && scope
                .directories
                .iter()
                .any(|root| is_inside_directory(directory, root, case_insensitive_paths))
    };
    table
        .processes
        .iter()
        .filter(|scanned| {
            scanned.has_tag(task_id)
                && !scanned.exited
                && !protected.contains(&scanned.pid)
                && scanned
                    .working_directory
                    .as_deref()
                    .filter(works_inside)
                    .is_some()
        })
        .collect()
}

/// The ones no other of them started.
#[must_use]
pub fn top_of_running<'a>(running: &[&'a ScannedProcess]) -> Vec<&'a ScannedProcess> {
    let pids: HashSet<u32> = running.iter().map(|scanned| scanned.pid).collect();
    running
        .iter()
        .filter(|scanned| !pids.contains(&scanned.parent_pid) || scanned.parent_pid == scanned.pid)
        .copied()
        .collect()
}

/// A task's whole tree, by tag alone. A stack's own dashboard can work outside the task's folders, and must
/// not read as its client.
#[derive(Debug, Clone, Default)]
pub struct TaskTree<'a> {
    pub pids: HashSet<u32>,
    pub query: ConnectionQuery<'a>,
}

#[must_use]
pub fn task_tree_of<'a>(
    table: ProcessTable<'a>,
    protected: &HashSet<u32>,
    task_id: &str,
) -> TaskTree<'a> {
    let is_free = |scanned: &ScannedProcess| !protected.contains(&scanned.pid);
    let reached = seeds_and_descendants(table.processes, |scanned| {
        scanned.has_tag(task_id) && is_free(scanned)
    });
    let listeners: Vec<&ScannedProcess> = reached
        .into_iter()
        .map(|index| &table.processes[index])
        .filter(|scanned| is_free(scanned))
        .collect();
    let pids: HashSet<u32> = listeners.iter().map(|scanned| scanned.pid).collect();
    let is_client = |scanned: &&ScannedProcess| !pids.contains(&scanned.pid) && !scanned.exited;
    let clients = table.processes.iter().filter(is_client).collect();
    TaskTree {
        query: ConnectionQuery { listeners, clients },
        pids,
    }
}

/// Whether a process outside the tree is connected to it.
#[must_use]
pub fn has_outside_client(read: &LocalConnectionRead, tree_pids: &HashSet<u32>) -> bool {
    read.pairs
        .iter()
        .any(|pair| tree_pids.contains(&pair.listener_pid) && !tree_pids.contains(&pair.client_pid))
}
