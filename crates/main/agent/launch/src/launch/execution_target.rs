//! The server a project runs an agent on.

use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_shared_types::{
    AgentExecutionServer, AgentProjectExecution, AgentProjectExecutionMode, ResolvedExecutionTarget,
};

/// Where the project runs this agent, or `None` for this computer.
///
/// # Errors
/// When the project asks for a server and none is set up.
pub fn resolve_execution_target(
    agent_name: &str,
    execution_servers: &IndexMap<String, AgentExecutionServer>,
    execution: &IndexMap<String, AgentProjectExecution>,
) -> Result<Option<ResolvedExecutionTarget>, UserConfigurationError> {
    let Some(usage) = execution
        .get(agent_name)
        .filter(|usage| usage.mode == AgentProjectExecutionMode::Remote)
    else {
        return Ok(None);
    };
    let server = execution_servers.get(agent_name);
    let Some((server, url)) = server.and_then(|server| {
        let url = server.url.clone().filter(|url| !url.is_empty())?;
        Some((server, url))
    }) else {
        return Err(UserConfigurationError::new(format!(
            "{agent_name} is set to remote execution for this project, but no server URL is configured. \
             Set one in Settings -> Agent."
        )));
    };
    Ok(Some(ResolvedExecutionTarget {
        url,
        auth: server.auth.clone(),
        working_directory: usage.working_directory.clone(),
    }))
}
