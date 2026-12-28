//! The two questions that stop nothing: what a paused task still runs, and who holds the memory.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{
    FailedLook, ReapError, Surroundings, TaggedReapTask, UNNAMED_LABEL, describe, live_root_pids,
    scan, scopes_of,
};
use crate::process_tag::census::{HostMemoryCensus, HostMemoryCensusRequest, sum_census};
use crate::process_tag::paths::Platform;
use crate::process_tag::plan::{ProcessTable, protected_pids};
use crate::process_tag::probe::{
    has_outside_client, running_in_task_folders, task_tree_of, top_of_running,
};
use crate::process_tag::scan::{ProcessReader, ScanOptions};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProbeRequest {
    pub tasks: Vec<TaggedReapTask>,
    pub main_pid: u32,
    /// Also look for somebody connected to what runs.
    pub read_connections: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbedProcess {
    pub pid: u32,
    pub start_key: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskProbe {
    pub task_id: String,
    pub processes: Vec<ProbedProcess>,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TaskProbeResult {
    pub entries: Vec<TaskProbe>,
    pub failed: bool,
}

/// Finds what each task runs in its folders.
pub fn probe_task_trees(
    request: &TaskProbeRequest,
    reader: &impl ProcessReader,
    surroundings: &impl Surroundings,
) -> TaskProbeResult {
    match probe(request, reader, surroundings) {
        Ok(entries) => TaskProbeResult {
            entries,
            failed: false,
        },
        Err(error) => {
            surroundings.report(FailedLook::TaskTreeProbe, &error);
            tracing::warn!("[STOP-SCRIPT] probe failed: {error}");
            TaskProbeResult {
                entries: Vec::new(),
                failed: true,
            }
        }
    }
}

fn probe(
    request: &TaskProbeRequest,
    reader: &impl ProcessReader,
    surroundings: &impl Surroundings,
) -> Result<Vec<TaskProbe>, ReapError> {
    let scopes = scopes_of(&request.tasks, surroundings)?;
    if scopes.is_empty() {
        return Ok(Vec::new());
    }
    reader.ready()?;
    let scan = scan(reader, ScanOptions::default())?;
    let table = ProcessTable {
        processes: &scan.processes,
        main_pid: request.main_pid,
        live_root_pids: &live_root_pids(surroundings),
    };
    let case_insensitive_paths = surroundings.platform().has_case_insensitive_paths();
    let protected = protected_pids(table);
    let mut entries = Vec::new();
    for (task_id, scope) in &scopes {
        let running =
            running_in_task_folders(table, &protected, task_id, scope, case_insensitive_paths);
        let tops = top_of_running(&running);
        let labels = describe(reader, &tops);
        let connected = !running.is_empty() && request.read_connections && {
            let tree = task_tree_of(table, &protected, task_id);
            let read = reader.connections(&tree.query.listeners, &tree.query.clients)?;
            has_outside_client(&read, &tree.pids)
        };
        let processes = tops.iter().map(|scanned| ProbedProcess {
            pid: scanned.pid,
            start_key: scanned.start_key.clone(),
            label: labels
                .get(&scanned.pid)
                .map_or(UNNAMED_LABEL, String::as_str)
                .to_owned(),
        });
        entries.push(TaskProbe {
            task_id: task_id.clone(),
            processes: processes.collect(),
            connected,
        });
    }
    Ok(entries)
}

/// Adds up who holds the committed memory. Windows only.
pub fn census_host_memory(
    request: &HostMemoryCensusRequest,
    reader: &impl ProcessReader,
    surroundings: &impl Surroundings,
) -> HostMemoryCensus {
    if surroundings.platform() != Platform::Windows {
        return HostMemoryCensus::empty(false, false);
    }
    census(request, reader, surroundings).unwrap_or_else(|error| {
        surroundings.report(FailedLook::HostMemoryCensus, &error);
        tracing::warn!("[host-memory] census failed: {error}");
        HostMemoryCensus::empty(true, true)
    })
}

fn census(
    request: &HostMemoryCensusRequest,
    reader: &impl ProcessReader,
    surroundings: &impl Surroundings,
) -> Result<HostMemoryCensus, ReapError> {
    reader.ready()?;
    let scan = scan(reader, ScanOptions { read_commit: true })?;
    let own_pid = surroundings.own_pid();
    let electron_pids: HashSet<u32> = request
        .electron_pids
        .iter()
        .copied()
        .chain([own_pid])
        .collect();
    let summed = sum_census(&scan.processes, &electron_pids, &surroundings.live_roots());
    let labels = describe(reader, &summed.label_targets());
    Ok(summed.named(&labels, &request.agent_process_names))
}
