//! The hooks of a session, and which servers and tools they answer for.

use std::io::ErrorKind;

use kangentic_agent_claude::claude::launch::browser_servers::ClaudeBrowserServers;
use kangentic_agent_claude::claude::launch::hook_manager::*;
use kangentic_agent_claude::claude::plan::plan_tool_approval::*;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::browser_policy_hook::McpServerDescription;
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_shared_types::EventType;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::computer::place_of;
use crate::fake_disk::FakeDisk;
use crate::outside::Warnings;
use crate::{Computer, Step, assert_constant, each_case};

fn hook() -> AgentHook {
    AgentHook::new("/app/agent-hook", Platform::Linux)
}

#[derive(Deserialize)]
struct Matched {
    matcher: String,
    command: String,
}

impl From<Matched> for MatchedCommand {
    fn from(Matched { matcher, command }: Matched) -> Self {
        Self { matcher, command }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    #[serde(default)]
    capture_prompt_text: bool,
    plan_approval_command: Option<String>,
    plan_tool_approval_command: Option<String>,
    background_shell_hint_command: Option<String>,
    browser_policy: Option<Matched>,
    design_edit: Option<Matched>,
    session_start_context: Option<String>,
    session_start_context_command: Option<String>,
}

impl From<Options> for BuildHooksOptions {
    fn from(options: Options) -> Self {
        Self {
            capture_prompt_text: options.capture_prompt_text,
            plan_approval_command: options.plan_approval_command,
            plan_tool_approval_command: options.plan_tool_approval_command,
            background_shell_hint_command: options.background_shell_hint_command,
            browser_policy: options.browser_policy.map(Into::into),
            design_edit: options.design_edit.map(Into::into),
            session_start_context: options.session_start_context,
            session_start_context_command: options.session_start_context_command,
        }
    }
}

#[test]
fn gives_a_session_its_hooks() {
    each_case("newer/build-hooks", |case| {
        let command = |event: EventType, directives: &[String]| {
            let words = [event.as_str()].into_iter();
            let words = words.chain(directives.iter().map(String::as_str));
            Ok(words.collect::<Vec<_>>().join(" "))
        };
        let options = case.argument::<Options>(1).into();
        case.assert_returns(&build_hooks(&command, case.argument(0), &options).unwrap());
    });
    each_case("event-command-arguments", |case| {
        let (hook, events): (_, String) = (hook(), case.argument(0));
        let command = claude_event_command(&hook, &events);
        let hooks =
            build_hooks(&command, ClaudeHooks::new(), &BuildHooksOptions::default()).unwrap();
        let command = hooks["SubagentStop"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let (_, arguments) = command.split_once("event-bridge ").unwrap();
        case.assert_returns(&arguments);
    });
}

#[test]
fn says_how_each_hook_answers() {
    assert_constant(
        "hook-specs",
        &json!([
            claude_plan_approval_spec(),
            claude_background_shell_hint_spec(),
            claude_session_start_context_reply("Hello"),
            claude_plan_tool_approval_matcher(),
            claude_plan_input_judged_tools(),
        ]),
    );
    each_case("browser-policy-spec", |case| {
        let config_path: String = case.argument(1);
        case.assert_returns(&claude_browser_policy_spec(case.argument(0), &config_path));
    });
    each_case("design-edit-spec", |case| {
        let folders: Vec<String> = case.argument(0);
        let machine = Computer::of(case).machine;
        case.assert_returns(&claude_design_edit_spec(&machine, &folders, None));
    });
}

#[test]
fn takes_its_hooks_out_of_a_folder() {
    each_case("remove-hooks", |case| {
        let computer = Computer::of(case);
        remove_hooks(&computer.machine, &hook(), "/repo");
        case.assert_files(&computer.disk.files());
    });
}

/// The original fails on such an entry, and logs that.
#[test]
fn says_when_a_folder_has_a_broken_hook() {
    const PATH: &str = "/repo/.claude/settings.local.json";
    for hooks in [
        json!([null]),
        json!([{ "hooks": "text" }]),
        json!([{ "hooks": [null] }]),
    ] {
        let computer = Computer::with(FakeDisk::default(), Platform::Linux);
        let text = json!({ "hooks": { "Stop": hooks } }).to_string();
        computer.disk.put(PATH, &text);
        let warnings = Warnings::listen();
        remove_hooks(&computer.machine, &hook(), "/repo");
        let said = warnings.all();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with(&format!("[removeHooks] Failed to update {PATH}: ")));
        assert_eq!(computer.disk.files()[PATH], text);
    }
}

#[test]
fn may_answer_for_what_the_rules_allow() {
    each_case("plan-tool-rules", |case| {
        let layers: Vec<ClaudePermissionLists> = case.argument(0);
        let rules = plan_tool_approval_rules(&layers, &case.argument::<Vec<String>>(1));
        case.assert_returns(&(rules.clone(), rules.map(claude_plan_tool_approval_spec)));
    });
    each_case("may-approve-plan-tool", |case| {
        case.assert_returns(&may_approve_claude_plan_tool(&case.argument::<String>(0)));
    });
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ServerStep {
    Change(Step),
    Ask(String),
}

/// A server as the original gives it, without what its file does not say.
fn description(server: McpServerDescription) -> Value {
    let mut members = Map::from_iter([("name".to_owned(), server.name.into())]);
    for (key, value) in [
        ("command", server.command),
        ("args", server.args),
        ("url", server.url),
    ] {
        members.extend(value.map(|value| (key.to_owned(), value)));
    }
    members.into()
}

#[test]
fn finds_the_servers_that_drive_a_browser() {
    for (fixture, platform) in [
        ("browser-servers-linux", Platform::Linux),
        ("browser-servers-win32", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::with(FakeDisk::default(), platform);
            let servers = ClaudeBrowserServers::new(computer.machine);
            let cwd: String = case.argument(1);
            let place = platform.is_windows().then(|| place_of(case, 2)).flatten();
            let mut answers = Vec::new();
            for step in case.argument::<Vec<ServerStep>>(0) {
                match step {
                    ServerStep::Change(change) => change.apply(&computer.disk),
                    ServerStep::Ask(ask) => {
                        assert_eq!(ask, "ask");
                        let configured = servers.configured(&cwd, place.as_ref());
                        let configured: Vec<Value> =
                            configured.into_iter().map(description).collect();
                        answers.push((configured, servers.names(&cwd, place.as_ref())));
                    }
                }
            }
            case.assert_returns(&answers);
        });
    }
}

const CLAUDE_JSON: &str = "/home/dev/.claude.json";

/// From `claude-browser-servers.test.ts`: Claude keeps a project under the path its links lead to.
#[test]
fn a_project_behind_a_link_has_its_servers() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let disk = &computer.disk;
    disk.put_folder("/real/project");
    disk.put_link("/linked", "/real");
    let browser = json!({ "mcpServers": { "e2e-browser": { "command": "npx", "args": ["@playwright/mcp"] } } });
    let claude_json =
        json!({ "projects": { "/real/project": browser, "/real/not-made-yet": browser } });
    disk.put(CLAUDE_JSON, claude_json.to_string());
    let servers = ClaudeBrowserServers::new(computer.machine.clone());
    for cwd in ["/linked/project", "/linked/not-made-yet"] {
        assert_eq!(
            servers.names(cwd, None),
            ["claude-in-chrome", "e2e-browser"],
            "{cwd}"
        );
    }
    assert_eq!(servers.names("/linked/other", None), ["claude-in-chrome"]);
}

/// The file grows to megabytes, and every start of a session asks.
#[test]
fn reads_the_state_file_once_while_it_stays_the_same() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    computer
        .disk
        .put(CLAUDE_JSON, r#"{"mcpServers":{"playwright":{}}}"#);
    let servers = ClaudeBrowserServers::new(computer.machine);
    let first = servers.names("/work", None);
    computer
        .disk
        .fail("read", CLAUDE_JSON, ErrorKind::PermissionDenied);
    assert_eq!(servers.names("/work", None), first);
    assert_eq!(first, ["claude-in-chrome", "playwright"]);
}
