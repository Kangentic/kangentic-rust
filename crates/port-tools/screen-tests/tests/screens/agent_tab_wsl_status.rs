//! What the Agent tab says about a program inside WSL: which distribution it is in, why nobody could run it, or that this agent does
//! not run from there. Without it a user with a wrong path reads only that the agent is missing.
use serde_json::{Value, json};

use crate::app::{create_project, launch_with, open_settings};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "AgentTab - CLI path status for a WSL path > a CLI found in a distro shows the WSL tag before its version",
        found,
    ),
    (
        "AgentTab - CLI path status for a WSL path > a failed probe shows Not found and the error it hit, as selectable text",
        failed,
    ),
    (
        "AgentTab - CLI path status for a WSL path > a probe error reads in sentence case, in a square pill like the row's tags",
        sentence_case,
    ),
    (
        "AgentTab - CLI path status for a WSL path > an agent without WSL support says so, with no line under the field, and names the agents that run from WSL in the status tip",
        unsupported,
    ),
]);

const IN_WSL: &str = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\claude";

/// The Agent tab with other answers for some agents.
#[track_caller]
fn open_tab(agents: &Value, project: &str) -> Page {
    let page = launch_with("__mockAgentListOverrides", agents);
    create_project(&page, project);
    open_settings(&page);
    page.get_by_role(&Role::exactly("button", "Agent")).click();
    page
}

fn status(page: &Page) -> Locator {
    page.get_by_test_id("agent-cli-status-claude")
}

/// The line under the field.
fn detail(page: &Page) -> Locator {
    page.get_by_test_id("agent-cli-detail-claude")
}

fn found() {
    let agents = json!({
        "claude": {
            "found": true, "path": IN_WSL, "version": "2.1.311",
            "cliTarget": { "kind": "wsl", "distro": "Ubuntu" }, "supportsWslCli": true,
        },
    });
    let page = open_tab(&agents, "wsl-status-found");
    expect(&status(&page)).to_contain_text("WSL: Ubuntu");
    expect(&status(&page)).to_contain_text("v2.1.311");
    expect(&detail(&page)).to_have_count(0);
}

fn failed() {
    let reason = "/usr/bin/env: 'node': No such file or directory";
    let agents = json!({
        "claude": {
            "found": false, "path": IN_WSL, "version": null,
            "cliTarget": { "kind": "wsl", "distro": "Ubuntu" }, "detectionError": reason, "supportsWslCli": true,
        },
    });
    let page = open_tab(&agents, "wsl-status-error");
    expect(&status(&page)).to_contain_text("Not found");
    expect(&detail(&page)).to_have_text(reason);
    expect(&detail(&page)).to_have_css("user-select", "text");
}

fn sentence_case() {
    let agents = json!({
        "claude": {
            "found": false, "path": r"C:\Tools\claude.exe", "version": null,
            "detectionError": "the file does not exist on disk",
        },
    });
    let page = open_tab(&agents, "wsl-status-sentence-case");
    expect(&detail(&page)).to_have_text("The file does not exist on disk");
    expect(&detail(&page)).to_have_css("border-top-style", "solid");
}

fn unsupported() {
    let agents = json!({
        "claude": {
            "found": false, "path": IN_WSL, "version": null,
            "cliTarget": { "kind": "wsl", "distro": "Ubuntu" }, "unsupportedTarget": true, "supportsWslCli": false,
        },
        "codex": { "supportsWslCli": true },
    });
    let page = open_tab(&agents, "wsl-status-unsupported");
    expect(&status(&page)).to_have_text("No WSL support");
    expect(&detail(&page)).to_have_count(0);
    expect(&status(&page))
        .to_have_accessible_description(pattern(r"^Kangentic runs .*Codex.* from WSL\.$", ""));
}
