//! The hooks and the MCP server an adapter puts into its CLI's settings.
//!
//! The original starts `node <script>` where the port starts the app's hook program, so a recording of a command
//! holds only what follows the script.

use std::collections::BTreeMap;
use std::io::ErrorKind;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, SshCliPlace, SshRoot, WslCliPlace};
use kangentic_agent_common::agent::hooks::hook_utils::{AgentHook, HookScript, HookShell};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::wsl_hook_paths;
use kangentic_agent_launch::hooks::*;
use kangentic_port_fixtures::Case;
use kangentic_shared_domain::agent::BackgroundCommandSpec;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fake_disk::FakeDisk;
use crate::{assert_constant, each_case};

const WINDOWS: Platform = Platform::Windows;
const URL: &str = "http://127.0.0.1:4100/mcp/p/s";

/// The place `record/hooks.ts` calls by this name.
fn place(name: &str) -> Option<CliPlace> {
    if name == "here" {
        return None;
    }
    if name == "ssh" {
        return Some(CliPlace::Ssh(SshCliPlace {
            host_id: "host-1".to_owned(),
            home: "/home/dev".to_owned(),
            shell_name: "bash".to_owned(),
            local_home: String::new(),
            roots: vec![SshRoot {
                local: r"C:\shop".to_owned(),
                host: "/home/dev/shop".to_owned(),
            }],
            linux_cli_path: None,
            files: None,
        }));
    }
    let facts = json!({
        "distro": "Ubuntu", "homeLinux": "/home/dev", "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev",
        "uncRoot": r"\\wsl.localhost\Ubuntu", "interactivePath": "/usr/bin", "env": {}, "networkingMode": name,
    });
    Some(CliPlace::Wsl(WslCliPlace {
        distro: "Ubuntu".to_owned(),
        facts: serde_json::from_value(facts).unwrap(),
        linux_cli_path: None,
    }))
}

fn hook() -> AgentHook {
    AgentHook::new("C:/app/agent-hook.exe", WINDOWS)
}

fn shell(case: &Case, index: usize) -> HookShell {
    match case.argument::<String>(index).as_str() {
        "cmd" => HookShell::Cmd,
        "bare-tokens" => HookShell::BareTokens,
        _ => HookShell::ShOrPowerShell,
    }
}

/// What follows the script's name in a command.
fn arguments_of(command: &str, script: HookScript) -> String {
    let (_, arguments) = command.split_once(script.as_str()).unwrap();
    arguments.trim_start().to_owned()
}

/// A CLI whose reply is `null` is not one without a reply.
fn background_spec(case: &Case, index: usize) -> BackgroundCommandSpec {
    let mut spec: BackgroundCommandSpec = case.argument(index);
    if case.raw_argument(index).unwrap().get("hintReply") == Some(&Value::Null) {
        spec.hint_reply = Some(Value::Null);
    }
    spec
}

#[test]
fn reports_a_command_left_running() {
    each_case("background-hooks", |case| {
        let spec = background_spec(case, 0);
        let command: Option<String> = case.argument(1);
        case.assert_returns(&json!({
            "launch": background_launch_directive(&spec),
            "stop": background_stop_directives(&spec),
            "hint": background_shell_hint_spec_of(&spec).map(|hint| serde_json::to_value(hint).unwrap()),
            "matcher": background_tool_matcher(&spec.launch.call.tools),
            "entries": nested_background_shell_hint_entries(&spec, command.as_deref()),
        }));
    });
    each_case("background-tool-matcher", |case| {
        case.assert_returns(&background_tool_matcher(&case.argument::<Vec<String>>(0)));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpOptions {
    mcp_server_enabled: Option<bool>,
    mcp_server_token: Option<String>,
    mcp_server_url: Option<String>,
}

fn is_offered(case: &Case) -> bool {
    let options: McpOptions = case.argument(0);
    let server = SessionMcpServer {
        enabled: options.mcp_server_enabled,
        url: options.mcp_server_url.as_deref(),
        token: options.mcp_server_token.as_deref(),
    };
    offers_mark_background_service(server, |_| case.argument(1))
}

#[test]
fn hints_only_at_a_tool_the_session_has() {
    each_case("mark-service-offer", |case| {
        case.assert_returns(&is_offered(case))
    });
    each_case("background-hint-arguments", |case| {
        let spec = background_spec(case, 2);
        let command =
            background_shell_hint_command_for(is_offered(case), &spec, shell(case, 3), &hook());
        let command = command.unwrap();
        case.assert_returns(
            &command.map(|command| arguments_of(&command, HookScript::BackgroundShellHint)),
        );
    });
    each_case("background-hint-wsl", |case| {
        let spec = background_spec(case, 2);
        let (paths, distro) = (wsl_hook_paths(r"C:\p\s1", WINDOWS), place("nat").unwrap());
        case.assert_returns(&wsl_background_shell_hint_command_for(
            is_offered(case),
            &spec,
            &paths,
            &distro,
            WINDOWS,
        ));
    });
}

#[test]
fn keeps_a_design_agent_to_its_drawings() {
    let tools = [("Edit", "file_path"), ("NotebookEdit", "notebook_path")].map(|(tool, field)| {
        FileChangeTool {
            tool: tool.to_owned(),
            path_field: field.to_owned(),
        }
    });
    for (fixture, platform) in [
        ("design-edit-spec-win32", WINDOWS),
        ("design-edit-spec-darwin", Platform::MacOs),
    ] {
        each_case(fixture, |case| {
            let disk = FakeDisk::default();
            for (folder, real) in case.argument::<BTreeMap<String, String>>(3) {
                disk.put_folder(&real);
                if folder.replace('\\', "/") != real.replace('\\', "/") {
                    disk.put_link(&folder, &real);
                }
            }
            let edit_folders: Vec<String> = case.argument(0);
            let place = place(&case.argument::<String>(1));
            let input = DesignEditInput {
                edit_folders: &edit_folders,
                file_change_tools: &tools,
                place: place.as_ref(),
                temp_directory: &case.argument::<String>(2),
            };
            let spec = design_edit_spec(&disk, platform, input, |reason| json!({ "deny": reason }));
            case.assert_returns(
                &json!({ "spec": spec, "matcher": design_edit_matcher(&spec.tools) }),
            );
        });
    }
    each_case("design-edit-arguments", |case| {
        let command = design_edit_command(&hook(), shell(case, 0), &case.argument(1)).unwrap();
        case.assert_returns(&arguments_of(&command, HookScript::DesignEdit));
    });
}

#[test]
fn answers_a_plan() {
    assert_constant(
        "plan-approval-placeholders",
        &[PLAN_APPROVAL_TOOL_INPUT, PLAN_APPROVAL_MODE],
    );
    each_case("plan-approval-arguments", |case| {
        let (decision, events): (String, String) = (case.argument(1), case.argument(2));
        let is_tool_spec = case.raw_argument(3).unwrap().get("modeField").is_some();
        let command = if is_tool_spec {
            let spec: PlanToolApprovalHookSpec = case.argument(3);
            plan_approval_command(&hook(), shell(case, 0), &decision, &events, &spec)
        } else {
            let spec: PlanApprovalHookSpec = case.argument(3);
            plan_approval_command(&hook(), shell(case, 0), &decision, &events, &spec)
        };
        case.assert_returns(&arguments_of(&command.unwrap(), HookScript::PlanApproval));
    });
}

#[test]
fn gives_a_cli_the_mcp_server_it_can_take() {
    for (fixture, platform) in [
        ("mcp-server", Platform::Linux),
        ("mcp-server-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let disk = FakeDisk::of(case);
            let place = place(&case.argument::<String>(0));
            let input = McpServerInput {
                url: URL,
                token: "secret",
                place: place.as_ref(),
                directory: &case.argument::<String>(1),
            };
            case.assert_result(&kangentic_mcp_server(&disk, platform, input));
            case.assert_files(&disk.files());
        });
    }
}

#[test]
fn gives_a_cli_a_relay_that_names_no_session() {
    each_case("mcp-relay", |case| {
        let disk = FakeDisk::of(case);
        let place = place(&case.argument::<String>(0));
        let copy_name: String = case.argument(1);
        case.assert_result(&kangentic_mcp_relay(
            &disk,
            WINDOWS,
            &hook(),
            place.as_ref(),
            r"C:\p",
            &copy_name,
        ));
        case.assert_files(&disk.files());
    });
    let disk = FakeDisk::default();
    let here =
        kangentic_mcp_relay(&disk, WINDOWS, &hook(), None, r"C:\p", "x-wsl-hook.sh").unwrap();
    assert_eq!(
        (&*here.command, here.args),
        ("C:/app/agent-hook.exe", vec!["mcp-relay-bridge".to_owned()])
    );
    assert!(disk.files().is_empty());
    assert_constant(
        "mcp-environments",
        &json!({
            "relay": kangentic_mcp_relay_env(URL, "secret"),
            "script": mcp_bridge_script_env(r"C:\p\s1", &place("nat").unwrap(), WINDOWS),
        }),
    );
}

#[test]
fn starts_a_relay_only_for_a_run_that_needs_one() {
    let distro = place("nat");
    let input = McpServerInput {
        url: URL,
        token: "secret",
        place: distro.as_ref(),
        directory: "/run",
    };
    let bridge = kangentic_mcp_server(&FakeDisk::default(), Platform::Linux, input).unwrap();
    let start = |directory: &str, events: &str| (directory.to_owned(), events.to_owned());
    assert_eq!(
        start_run_mcp_relay("/run", Platform::Linux, Some(&bridge), start),
        Some(("/run".to_owned(), "/run/events.jsonl".to_owned()))
    );
    let here = McpServerInput {
        place: None,
        ..input
    };
    let direct = kangentic_mcp_server(&FakeDisk::default(), Platform::Linux, here).unwrap();
    for server in [Some(&direct), None] {
        assert_eq!(
            start_run_mcp_relay("/run", Platform::Linux, server, start),
            None
        );
    }
}

const PROGRAM: &str = "/app/agent-hook";
const COPY: &str = "/w/.kangentic/x-hook";

/// The copy, and how often it was written.
fn copied(disk: &FakeDisk, platform: Platform) -> std::io::Result<(String, usize)> {
    let before = disk.count("write");
    let path = copy_hook_program_into(disk, platform, PROGRAM, "/w", "x-hook")?;
    Ok((path.replace('\\', "/"), disk.count("write") - before))
}

/// The cases of the original's `workspace-bridge-copy.test.ts`.
#[test]
fn copies_the_hook_program_when_it_changed() {
    let disk = FakeDisk::default();
    disk.put(PROGRAM, "one");
    let path = copied(&disk, Platform::Linux).unwrap().0;
    assert_eq!((&*path, &*disk.files()[COPY]), (COPY, "one"));
    assert_eq!(copied(&disk, Platform::Linux).unwrap().1, 0);
    // The same length says nothing.
    disk.put(PROGRAM, "two");
    assert!(copied(&disk, Platform::Linux).unwrap().1 > 0);
    assert_eq!(disk.files()[COPY], "two");
    disk.remove(PROGRAM);
    assert!(copied(&disk, Platform::Linux).is_err());
    assert_eq!(disk.files()[COPY], "two");
}

/// Linux does not write into a program that runs, and lets another take its name.
#[test]
fn replaces_a_copy_that_runs() {
    let disk = FakeDisk::default();
    disk.put(PROGRAM, "new");
    disk.put(COPY, "old");
    disk.fail("write", COPY, ErrorKind::ExecutableFileBusy);
    assert_eq!(copied(&disk, Platform::Linux).unwrap().0, COPY);
    assert_eq!(disk.files()[COPY], "new");
    assert_eq!(disk.files().len(), 2);
}

/// Windows does not replace a program that runs, and lets it move.
#[test]
fn moves_a_copy_that_runs_out_of_the_way_on_windows() {
    let disk = FakeDisk::default();
    disk.put(PROGRAM, "new");
    disk.put(COPY, "old");
    disk.put(&format!("{COPY}.old"), "older");
    disk.fail("replace", COPY, ErrorKind::PermissionDenied);
    assert!(copied(&disk, Platform::Linux).is_err());
    // The copy that got no place is gone.
    assert_eq!(disk.files().len(), 3);
    assert_eq!(copied(&disk, WINDOWS).unwrap().0, COPY);
    let files = disk.files();
    assert_eq!(
        (
            files.len(),
            &*files[COPY],
            &*files["/w/.kangentic/x-hook.old"]
        ),
        (3, "new", "old")
    );
}

/// The hooks of a running session name the copy, so an old one is better than none.
#[test]
fn puts_the_old_copy_back_when_the_new_one_gets_no_place() {
    let disk = FakeDisk::default();
    disk.put(PROGRAM, "new");
    disk.put(COPY, "old");
    // Once while the old copy is there, and once after it moved out of the way.
    disk.refuse_renames_onto(COPY, 2);
    assert_eq!(
        copied(&disk, WINDOWS).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    let files = disk.files();
    assert_eq!((files.len(), &*files[COPY]), (2, "old"));
}
