//! `browser-policy-hook.ts`: the hook and the prompt that keep an agent to the app's own browser.

use indexmap::IndexSet;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::hook_utils::{AgentHook, HookCommandError, HookScript, HookShell, encode_hook_spec};
use crate::js_regex::escape;

/// Where the refused tool's name goes in a reply.
pub const BROWSER_POLICY_TOOL_PLACEHOLDER: &str = "{{tool}}";

pub const BROWSER_POLICY_DENY_TEXT: &str = concat!(
    "Kangentic blocked {{tool}}: the Kangentic browser is the only browser in this session. ",
    "Call kangentic_browser_open_pane with the URL, a purpose and a reason, then use the kangentic_browser_* tools. ",
    "kangentic_browser_screenshot, _screenshot_element, _query_dom (page HTML) and _eval take saveToFile to write a large capture to a file. ",
    "Do not switch to a Playwright, Puppeteer or Selenium script instead."
);

pub const BROWSER_POLICY_PROMPT: &str = concat!(
    "BROWSER: The Kangentic browser (the kangentic_browser_* tools) is the only browser you drive. ",
    "That holds for any page (localhost, staging, production or a third-party site) and any purpose: checking the app, capturing screenshots or DOM for your work or an artifact, comparing production with a local build, or scraping. ",
    "Do not use mcp__playwright__* tools, mcp__claude-in-chrome__* tools, chrome-devtools or puppeteer MCP servers, a computer-use tool, or a Playwright, Puppeteer or Selenium script you write yourself. ",
    "Each drives a different browser from the pane the user watches, and Kangentic blocks those MCP tools in this session. ",
    "Running the project test suite (npx playwright test) is not driving a browser and is fine. ",
    "Open a browser only when the work needs one, and when it does, use this one. ",
    "If no pane is open, call kangentic_browser_open_pane with the URL, a purpose and a reason; you do not need to ask. ",
    "For a large capture, pass saveToFile to kangentic_browser_screenshot, _screenshot_element, _query_dom (page HTML) or _eval: it writes the capture to a file and returns the path. ",
    "Copy or publish a screenshot from the filePath it names, inside your working directory, never from the path your client gives the image, which needs approval. With no filePath, use saveToFile."
);

/// What the name of a server that drives a browser holds.
pub const BROWSER_SERVER_NAME_TOKENS: [&str; 5] = [
    "playwright",
    "puppeteer",
    "chrome-devtools",
    "claude-in-chrome",
    "browsermcp",
];

/// What the command or the address of one holds.
const BROWSER_SERVER_PACKAGE_TOKENS: [&str; 7] = [
    "@playwright/mcp",
    "playwright-mcp",
    "mcp-server-playwright",
    "chrome-devtools-mcp",
    "puppeteer",
    "@browsermcp/mcp",
    "browserbase",
];

const KANGENTIC_SERVER_NAME: &str = "kangentic";

/// `McpServerDescription`: a server from an agent's settings, whose values can be anything.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct McpServerDescription {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<Value>,
}

/// `isBrowserAutomationServer(server)`: by the package it starts, whatever the user named it, or by its name.
#[must_use]
pub fn is_browser_automation_server(server: &McpServerDescription) -> bool {
    if server.name == KANGENTIC_SERVER_NAME {
        return false;
    }
    let args = server.args.as_ref().and_then(Value::as_array);
    let launch: Vec<&str> = (server.command.iter())
        .chain(args.into_iter().flatten())
        .chain(&server.url)
        .filter_map(Value::as_str)
        .collect();
    let launch = launch.join(" ").to_lowercase();
    let name = server.name.to_lowercase();
    BROWSER_SERVER_PACKAGE_TOKENS
        .iter()
        .any(|token| launch.contains(token))
        || BROWSER_SERVER_NAME_TOKENS
            .iter()
            .any(|token| name.contains(token))
}

/// `toolNameServerSegment(serverName)`: a server's name as a tool's name holds it.
#[must_use]
pub fn tool_name_server_segment(server_name: &str) -> String {
    let mut segment = String::with_capacity(server_name.len());
    for character in server_name.chars() {
        if character.is_ascii_alphanumeric() || "_-".contains(character) {
            segment.push(character);
        } else {
            // An emoji is two characters to JavaScript.
            segment.push_str(&"_".repeat(character.len_utf16()));
        }
    }
    segment
}

const MCP_TOOL_PREFIX: &str = "mcp__";
const MCP_SERVER_SEPARATOR: &str = "__";

/// `browserServerToolPrefix(serverName)`
#[must_use]
pub fn browser_server_tool_prefix(server_name: &str) -> String {
    format!(
        "{MCP_TOOL_PREFIX}{}{MCP_SERVER_SEPARATOR}",
        tool_name_server_segment(server_name)
    )
}

/// `BrowserPolicyHookSpec`: what the hook reads, from its command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPolicyHookSpec {
    pub tool_field: String,
    pub tool_prefix: String,
    pub server_separator: String,
    pub servers: Vec<String>,
    pub server_tokens: Vec<String>,
    /// The app's settings, where the hook reads the switch each time.
    pub config_path: String,
    pub enabled_path: Vec<String>,
    pub enabled_default: bool,
    /// What the hook prints to refuse.
    pub reply: Value,
}

/// Where the settings hold the switch.
pub const BROWSER_AUTOMATION_ENABLED_PATH: [&str; 2] = ["browserAutomation", "enabled"];
pub const BROWSER_AUTOMATION_ENABLED_DEFAULT: bool = true;

/// What an adapter gives for [`browser_policy_spec`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPolicyInput {
    pub tool_field: String,
    /// `mcp__` when it is missing.
    pub tool_prefix: Option<String>,
    /// `__` when it is missing.
    pub server_separator: Option<String>,
    pub servers: Vec<String>,
    pub config_path: String,
    pub reply: Value,
}

/// `browserPolicySpec(input)`
#[must_use]
pub fn browser_policy_spec(input: BrowserPolicyInput) -> BrowserPolicyHookSpec {
    let segments = input
        .servers
        .iter()
        .map(|server| tool_name_server_segment(server));
    let segments: IndexSet<String> = segments.collect();
    BrowserPolicyHookSpec {
        tool_field: input.tool_field,
        tool_prefix: input
            .tool_prefix
            .unwrap_or_else(|| MCP_TOOL_PREFIX.to_owned()),
        server_separator: input
            .server_separator
            .unwrap_or_else(|| MCP_SERVER_SEPARATOR.to_owned()),
        servers: segments.into_iter().collect(),
        server_tokens: BROWSER_SERVER_NAME_TOKENS.map(str::to_owned).to_vec(),
        config_path: input.config_path,
        enabled_path: BROWSER_AUTOMATION_ENABLED_PATH.map(str::to_owned).to_vec(),
        enabled_default: BROWSER_AUTOMATION_ENABLED_DEFAULT,
        reply: input.reply,
    }
}

fn any_case_pattern(token: &str) -> String {
    let either_case = |character: char| {
        let lower: String = character.to_lowercase().collect();
        let upper: String = character.to_uppercase().collect();
        if lower == upper {
            escape(character.encode_utf8(&mut [0; 4]))
        } else {
            format!("[{upper}{lower}]")
        }
    };
    token.chars().map(either_case).collect()
}

/// `browserPolicyMatcher(spec)`: the tools the CLI runs the hook for, as a JavaScript pattern.
#[must_use]
pub fn browser_policy_matcher(
    tool_prefix: &str,
    server_separator: &str,
    servers: &[String],
    server_tokens: &[String],
) -> String {
    let tokens: IndexSet<String> = server_tokens
        .iter()
        .map(|token| any_case_pattern(token))
        .collect();
    let servers: IndexSet<String> = servers.iter().map(|server| escape(server)).collect();
    let alternatives: Vec<String> = tokens.into_iter().chain(servers).collect();
    format!(
        "{}(?!{}).*(?:{}).*",
        escape(tool_prefix),
        escape(&format!("{KANGENTIC_SERVER_NAME}{server_separator}")),
        alternatives.join("|")
    )
}

impl BrowserPolicyHookSpec {
    /// [`browser_policy_matcher`] for this spec.
    #[must_use]
    pub fn matcher(&self) -> String {
        browser_policy_matcher(
            &self.tool_prefix,
            &self.server_separator,
            &self.servers,
            &self.server_tokens,
        )
    }
}

/// `buildBrowserPolicyCommand(windowsShell, bridgePath, spec)`
///
/// # Errors
/// When the shell cannot carry the program's path.
pub fn browser_policy_command(
    hook: &AgentHook,
    windows_shell: HookShell,
    spec: &BrowserPolicyHookSpec,
) -> Result<String, HookCommandError> {
    hook.command(
        windows_shell,
        HookScript::BrowserPolicy,
        &[encode_hook_spec(spec)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;
    use crate::agent::hooks::hook_utils::tests::{as_original, hook_on};
    use kangentic_port_fixtures::{Case, load};

    fn cases(name: &str) -> impl Iterator<Item = Case> {
        load(env!("CARGO_MANIFEST_DIR"), name).into_iter()
    }

    #[test]
    fn knows_a_browser_server_as_the_original() {
        for case in cases("browser-server") {
            case.assert_returns(&is_browser_automation_server(&case.argument(0)));
        }
        for case in cases("browser-server-prefix") {
            case.assert_returns(&browser_server_tool_prefix(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn writes_the_spec_the_matcher_and_the_command_as_the_original() {
        for case in cases("browser-policy-spec") {
            case.assert_returns(&browser_policy_spec(case.argument(0)));
        }
        for case in cases("browser-policy-matcher") {
            let spec: Value = case.argument(0);
            let list =
                |key: &str| serde_json::from_value::<Vec<String>>(spec[key].clone()).unwrap();
            let text = |key: &str| spec[key].as_str().unwrap();
            case.assert_returns(&browser_policy_matcher(
                text("toolPrefix"),
                text("serverSeparator"),
                &list("servers"),
                &list("serverTokens"),
            ));
        }
        let hook = hook_on(Platform::Windows);
        for case in cases("browser-policy-command") {
            let shell = case.argument(0);
            let command = browser_policy_command(&hook, shell, &case.argument(2));
            case.assert_result(&as_original(
                &hook,
                shell,
                HookScript::BrowserPolicy,
                command,
            ));
        }
    }
}
