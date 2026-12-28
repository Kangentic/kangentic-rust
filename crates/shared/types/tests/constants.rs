//! The message names, the docs links and the plain constants are the original's.

use std::collections::HashSet;

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::*;
use serde_json::json;

fn only_case(fixture: &str) -> Case {
    let mut cases = load(env!("CARGO_MANIFEST_DIR"), fixture);
    assert_eq!(cases.len(), 1);
    cases.remove(0)
}

#[test]
fn message_names() {
    only_case("ipc-channels").assert_returns(&ipc::ALL);
    let texts: HashSet<&str> = ipc::ALL.iter().map(|(_, text)| *text).collect();
    assert_eq!(texts.len(), ipc::ALL.len(), "two messages share a text");
}

#[test]
fn error_prefixes() {
    only_case("ipc-error-prefixes").assert_returns(&[
        ipc::PROJECT_PATH_MISSING_PREFIX,
        ipc::PROJECT_NOT_FOUND_PREFIX,
        ipc::PROJECT_FOLDER_NOT_WRITABLE_PREFIX,
    ]);
}

#[test]
fn docs_links() {
    only_case("docs-links").assert_returns(&(DOCS_BASE_URL, DOCS_URLS));
}

#[test]
fn unions_the_original_also_keeps_as_a_list() {
    only_case("runtime-lists").assert_returns(&json!({
        "PRMergeReadiness": PRMergeReadiness::ALL,
        "SwimlaneRole": SwimlaneRole::ALL,
        "EventType": EventType::ALL,
        "AgentTool": AgentTool::ALL,
        "IdleReason": IdleReason::ALL,
        "PromptReason": PromptReason::ALL,
        "MobileCapabilityVerb": MobileCapabilityVerb::ALL,
        "AgentStartupScreen": AgentStartupScreen::ALL,
        "ProgramStatusState": ProgramStatusState::ALL,
        "Activity": Activity::ALL,
        "BrowserPaneVisibility": BrowserPaneVisibility::ALL,
        "BrowserPaneOpenPurpose": BrowserPaneOpenPurpose::ALL,
        "KnowledgeGraphGranularity": KnowledgeGraphGranularity::ALL,
    }));
}

#[test]
fn plain_constants() {
    only_case("plain-constants").assert_returns(&json!({
        "UNNAMED_FORK_REPOSITORY": UNNAMED_FORK_REPOSITORY,
        "RATE_LIMIT_RESET_EPSILON_SECONDS": RATE_LIMIT_RESET_EPSILON_SECONDS,
        "ACTIVITY_TAB": ACTIVITY_TAB,
        "WORKSPACE_SCHEMA_VERSION": WORKSPACE_SCHEMA_VERSION,
        "MAX_DEVICE_NAME_LENGTH": MAX_DEVICE_NAME_LENGTH,
        "BROWSER_PANE_OPEN_TIMEOUT_MS": BROWSER_PANE_OPEN_TIMEOUT_MS,
        "BROWSER_PANE_REASON_MAX_LENGTH": BROWSER_PANE_REASON_MAX_LENGTH,
        "COMMAND_RAIL_DEFAULT_WIDTH_PX": COMMAND_RAIL_DEFAULT_WIDTH_PX,
        "DEFAULT_AGENT_ACCOUNTS_CONFIG": AgentAccountsConfig::default(),
    }));
}
