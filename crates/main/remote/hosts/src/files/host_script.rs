//! `src/main/remote/host-script.ts`: runs a project's own script on its host.

use kangentic_remote_link::protocol::messages::HostCommandResult;
use kangentic_shared_domain::js::compare_units;

use crate::error::{HostError, Result};
use crate::files::host_transfer::{HostVariables, ProjectHosts, command};

const WRAPPER: &str = r#"sh -c "$1" kangentic-script </dev/null >/dev/null 2>&1"#;
/// Linux takes no larger one.
const MAX_VARIABLE_BYTES: usize = 32 * 1024;
const MAX_ENVIRONMENT_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct HostScriptRun {
    pub script: String,
    pub environment: HostVariables,
    pub timeout_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostScriptResult {
    pub result: HostCommandResult,
    /// The names of the variables that were too large to send.
    pub omitted_variables: Vec<String>,
}

/// The variables that fit a command, smallest first, and the names of the rest.
#[must_use]
pub fn bounded_host_environment(environment: &HostVariables) -> (HostVariables, Vec<String>) {
    let mut by_size: Vec<_> = environment
        .iter()
        .map(|(name, value)| (name, value, name.len() + value.len()))
        .collect();
    by_size.sort_by_key(|(_, _, bytes)| *bytes);
    let mut total = 0;
    let (mut fits, mut omitted) = (HostVariables::new(), Vec::new());
    for (name, value, bytes) in by_size {
        if bytes > MAX_VARIABLE_BYTES || total + bytes > MAX_ENVIRONMENT_BYTES {
            omitted.push(name.clone());
            continue;
        }
        fits.insert(name.clone(), value.clone());
        total += bytes;
    }
    omitted.sort_by(|left, right| compare_units(left, right));
    (fits, omitted)
}

/// Runs scripts in one folder of a project on a host.
#[derive(Clone)]
pub struct HostScriptRunner {
    hosts: ProjectHosts,
    host_id: String,
    folder: String,
}

/// `None` for a project on this computer.
pub fn host_script_runner(
    hosts: &ProjectHosts,
    project_path: Option<&str>,
    local_folder: &str,
) -> Result<Option<HostScriptRunner>> {
    let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
        return Ok(None);
    };
    let paths = hosts.paths_of(project_path)?;
    let folder = paths.to_agent(local_folder);
    Ok(paths.host_id.map(|host_id| HostScriptRunner {
        hosts: hosts.clone(),
        folder,
        host_id,
    }))
}

impl HostScriptRunner {
    pub async fn run(&self, run: HostScriptRun) -> Result<HostScriptResult> {
        let access = (self.hosts.access)(&self.host_id).ok_or_else(|| {
            HostError::refusal("This project's host is not available, so the script did not run.")
        })?;
        let (fits, omitted_variables) = bounded_host_environment(&run.environment);
        let args = ["-c", WRAPPER, "kangentic-script", &run.script];
        let mut request = command("sh", &args, run.timeout_ms);
        request.cwd = Some(self.folder.clone());
        request.env = Some(fits);
        let result = access.run_command(request).await?;
        Ok(HostScriptResult {
            result,
            omitted_variables,
        })
    }
}

#[cfg(test)]
mod tests;
