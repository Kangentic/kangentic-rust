//! `src/main/remote/host-attachments.ts`: puts a prompt's attachments on the project's host.

use std::collections::HashSet;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::map_with_concurrency::map_with_concurrency;
use tokio::time::Instant;

use crate::disk::{Disk, read_error};
use crate::error::{HostError, Result};
use crate::files::host_transfer::{
    HOST_NOT_AVAILABLE, ProjectHosts, StopCheck, host_file_sizes, write_host_bytes,
};
use crate::{blocking, lock};

/// How long all the copies of one prompt may take.
pub const COPY_BUDGET: Duration = Duration::from_secs(120);
const COPY_CONCURRENCY: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentCopyFailure {
    pub host_path: String,
    pub reason: String,
}

/// Copies the files that the host does not have in the same size. Nothing for a project on this computer.
pub async fn copy_attachments_to_host(
    hosts: &ProjectHosts,
    disk: &Arc<dyn Disk>,
    project_path: Option<&str>,
    local_paths: &[String],
    signal: Option<StopCheck<'_>>,
    budget: Duration,
) -> Result<Vec<AttachmentCopyFailure>> {
    let Some(project_path) =
        project_path.filter(|path| !path.is_empty() && !local_paths.is_empty())
    else {
        return Ok(Vec::new());
    };
    let paths = hosts.paths_of(project_path)?;
    let Some(host_id) = &paths.host_id else {
        return Ok(Vec::new());
    };
    let host_paths: Vec<String> = local_paths
        .iter()
        .map(|path| paths.to_agent(path))
        .collect();
    let all_failed = |reason: &str| {
        let failure = |host_path: &String| AttachmentCopyFailure {
            host_path: host_path.clone(),
            reason: reason.to_owned(),
        };
        host_paths.iter().map(failure).collect()
    };
    let Some(access) = (hosts.access)(host_id) else {
        return Ok(all_failed(HOST_NOT_AVAILABLE));
    };
    let sizes_on_host = match host_file_sizes(&*access, &host_paths).await {
        Ok(sizes) => sizes,
        Err(error) => return Ok(all_failed(error.message())),
    };
    let ends_at = Instant::now() + budget;
    let reason = Mutex::new(None);
    // `AbortSignal.any`: what stopped the copies first stays the reason.
    let stop = || {
        let mut reason = lock(&reason);
        let is_over = || {
            (Instant::now() >= ends_at)
                .then(|| HostError::new("The operation was aborted due to timeout"))
        };
        if reason.is_none() {
            *reason = signal.and_then(|signal| signal()).or_else(is_over);
        }
        reason.clone()
    };
    let failures = map_with_concurrency(local_paths, COPY_CONCURRENCY, |local_path, index| {
        let (host_path, on_host) = (&host_paths[index], sizes_on_host[index]);
        let (access, stop) = (&*access, &stop);
        async move {
            let copy = async {
                if on_host.is_some() && on_host == local_size(disk, local_path).await {
                    return Ok(());
                }
                let bytes = local_bytes(disk, local_path).await?;
                write_host_bytes(access, host_path, &bytes, Some(stop), None).await
            };
            let failure = copy
                .await
                .err()
                .map(|error: HostError| AttachmentCopyFailure {
                    host_path: host_path.clone(),
                    reason: error.message().to_owned(),
                });
            Ok::<_, Infallible>(failure)
        }
    });
    let copied = async {
        tokio::pin!(failures);
        tokio::select! {
            biased;
            copied = &mut failures => copied,
            () = tokio::time::sleep_until(ends_at) => {
                // Looked at now: a caller's stop that comes later is not the first. It writes down why it stopped, and the
                // answer is read after the copy has ended.
                let _ = stop();
                failures.await
            }
        }
    };
    match copied.await {
        Ok(failures) => Ok(failures.into_iter().flatten().collect()),
        Err(never) => match never {},
    }
}

async fn local_size(disk: &Arc<dyn Disk>, path: &str) -> Option<u64> {
    let (disk, path) = (disk.clone(), path.to_owned());
    blocking(move || disk.stat(&path))
        .await
        .ok()
        .map(|stat| stat.size)
}

async fn local_bytes(disk: &Arc<dyn Disk>, path: &str) -> Result<Vec<u8>> {
    let (disk, asked) = (disk.clone(), path.to_owned());
    let read = blocking(move || {
        let bytes = disk.read(&asked);
        bytes.map_err(|error| read_error(&*disk, &error, &asked))
    });
    read.await
}

/// The attachment lines of a prompt, with a note in place of each file that did not arrive.
#[must_use]
pub fn with_failed_attachments_noted(
    attachments_text: &str,
    failures: &[AttachmentCopyFailure],
) -> String {
    if failures.is_empty() {
        return attachments_text.to_owned();
    }
    let failed: HashSet<&str> = failures
        .iter()
        .map(|failure| failure.host_path.as_str())
        .collect();
    let arrived = attachments_text
        .split('\n')
        .filter(|line| !line.is_empty() && !failed.contains(line))
        .map(str::to_owned);
    let notes = failures.iter().map(|failure| {
        let name = Platform::Linux.basename(&failure.host_path);
        format!(
            "(Not copied to this host, so not readable here: {name}. {})",
            failure.reason
        )
    });
    let lines: Vec<String> = arrived.chain(notes).collect();
    format!("\n{}", lines.join("\n"))
}

/// Copies the files and gives the prompt's attachment lines as they are after it.
pub async fn with_attachments_on_host(
    hosts: &ProjectHosts,
    disk: &Arc<dyn Disk>,
    project_path: Option<&str>,
    local_paths: &[String],
    attachments_text: Option<String>,
    signal: Option<StopCheck<'_>>,
) -> Result<Option<String>> {
    let failures =
        copy_attachments_to_host(hosts, disk, project_path, local_paths, signal, COPY_BUDGET)
            .await?;
    if failures.is_empty() {
        return Ok(attachments_text);
    }
    let text = attachments_text.unwrap_or_default();
    Ok(Some(with_failed_attachments_noted(&text, &failures)))
}

#[cfg(test)]
mod tests;
