//! Stops one process the user picked, and everything under it.

use kangentic_shared_types::LeftoverStopOutcome;
use serde::{Deserialize, Serialize};

use super::{
    REAP_GRACE_MS, ReapError, ReapFailureCode, ReapPass, SURVIVOR_CHECK_MS, Surroundings, kill_all,
    live_root_pids, running_identities, scan,
};
use crate::process_tag::plan::{ProcessTable, safety_protected_pids, subtree_of};
use crate::process_tag::scan::{
    KillStrength, ProcessReader, ScanOptions, ScannedProcess, ToolFailureCause,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopProcessRequest {
    pub pid: u32,
    /// Empty when the caller read the process another way, and then `started_at_ms` names it.
    pub start_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_ms: Option<i64>,
    pub main_pid: u32,
}

impl StopProcessRequest {
    fn names(&self, scanned: &ScannedProcess) -> bool {
        if scanned.pid != self.pid || scanned.start_key.is_empty() {
            return false;
        }
        if self.start_key.is_empty() {
            return self.started_at_ms.is_some() && scanned.started_at_ms == self.started_at_ms;
        }
        scanned.start_key == self.start_key
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopProcessResult {
    pub outcome: LeftoverStopOutcome,
    pub failure_code: Option<ReapFailureCode>,
    pub failure_pass: Option<ReapPass>,
    pub failure_cause: Option<ToolFailureCause>,
    pub failure_reason: Option<String>,
}

impl StopProcessResult {
    #[must_use]
    pub const fn answer(outcome: LeftoverStopOutcome) -> Self {
        Self {
            outcome,
            failure_code: None,
            failure_pass: None,
            failure_cause: None,
            failure_reason: None,
        }
    }
}

/// Stops the process and its tree. Kangentic's own processes and every open terminal are left alone.
pub fn stop_process_tree(
    request: &StopProcessRequest,
    reader: &impl ProcessReader,
    surroundings: &impl Surroundings,
) -> StopProcessResult {
    let mut pass = ReapPass::First;
    match stop(request, reader, surroundings, &mut pass) {
        Ok(outcome) => StopProcessResult::answer(outcome),
        Err(error) => StopProcessResult {
            outcome: LeftoverStopOutcome::Failed,
            failure_code: Some(error.code()),
            failure_pass: Some(pass),
            failure_cause: error.cause(),
            failure_reason: Some(error.to_string()),
        },
    }
}

fn stop(
    request: &StopProcessRequest,
    reader: &impl ProcessReader,
    surroundings: &impl Surroundings,
    pass: &mut ReapPass,
) -> Result<LeftoverStopOutcome, ReapError> {
    let first = scan(reader, ScanOptions::default())?;
    let named = first
        .processes
        .iter()
        .find(|scanned| request.names(scanned));
    let Some(target) = named.filter(|scanned| !scanned.exited) else {
        return Ok(LeftoverStopOutcome::Ended);
    };
    let safe = safety_protected_pids(ProcessTable {
        processes: &first.processes,
        main_pid: request.main_pid,
        live_root_pids: &live_root_pids(surroundings),
    });
    if safe.contains(&target.pid) {
        return Ok(LeftoverStopOutcome::Failed);
    }
    let tree = subtree_of(target, &first.processes, &safe);
    if tree.is_empty() {
        return Ok(LeftoverStopOutcome::Failed);
    }
    kill_all(reader, &tree, KillStrength::Graceful);
    surroundings.wait(REAP_GRACE_MS);

    *pass = ReapPass::Second;
    let running = running_identities(&scan(reader, ScanOptions::default())?);
    let survivors: Vec<&ScannedProcess> = tree
        .into_iter()
        .filter(|scanned| running.contains(&scanned.identity()))
        .collect();
    if survivors.is_empty() {
        return Ok(LeftoverStopOutcome::Stopped);
    }
    kill_all(reader, &survivors, KillStrength::Force);
    surroundings.wait(SURVIVOR_CHECK_MS);

    *pass = ReapPass::Last;
    let running = running_identities(&scan(reader, ScanOptions::default())?);
    let outlived = survivors
        .iter()
        .any(|survivor| running.contains(&survivor.identity()));
    Ok(if outlived {
        LeftoverStopOutcome::Failed
    } else {
        LeftoverStopOutcome::Stopped
    })
}
