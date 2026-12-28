//! Every link from the app into the docs site. The website keeps these paths where they are.

/// The docs site.
pub const DOCS_BASE_URL: &str = "https://kangentic.com";

macro_rules! docs_urls {
    ($($(#[$meta:meta])* $name:ident, $key:literal = $path:literal;)+) => {
        $($(#[$meta])* pub const $name: &str = concat!("https://kangentic.com", $path);)+

        /// Every docs link, by the name the original gives it, in its order.
        pub const DOCS_URLS: &[(&str, &str)] = &[$(($key, $name),)+];
    };
}

docs_urls! {
    /// Getting started.
    DOCS_GETTING_STARTED_URL, "gettingStarted" = "/getting-started/";
    /// The phone app.
    DOCS_MOBILE_URL, "mobile" = "/mobile/";
    /// Pairing a phone.
    DOCS_MOBILE_PAIRING_URL, "mobilePairing" = "/mobile/pairing/";
    /// The relay a phone connects through.
    DOCS_RELAY_URL, "relay" = "/relay/";
    /// The MCP server.
    DOCS_MCP_SERVER_URL, "mcpServer" = "/mcp-server/";
    /// Workflows.
    DOCS_WORKFLOWS_URL, "workflows" = "/features/workflows/";
    /// Columns and their automations.
    DOCS_COLUMNS_AND_AUTOMATIONS_URL, "columnsAndAutomations" = "/features/columns-and-automations/";
}
