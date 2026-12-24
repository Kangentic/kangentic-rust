//! The server the agents connect to.

pub mod connection_check;

/// `McpHttpServerHandle`: where the server that runs now is.
#[derive(Clone, PartialEq, Eq)]
pub struct McpServerAddress {
    /// `http://127.0.0.1:<port>/mcp`
    pub base_url: String,
    /// New at each start of the app. A client sends it as `X-Kangentic-Token`.
    pub token: String,
}

impl McpServerAddress {
    /// `urlForProject(projectId)`
    #[must_use]
    pub fn url_for_project(&self, project_id: &str) -> String {
        format!("{}/{project_id}", self.base_url)
    }
}

impl std::fmt::Debug for McpServerAddress {
    /// The token stays out of a log.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = formatter.debug_struct("McpServerAddress");
        shown.field("base_url", &self.base_url).finish_non_exhaustive()
    }
}
