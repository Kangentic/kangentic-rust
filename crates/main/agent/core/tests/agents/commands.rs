//! What each adapter makes of the options of a start, and of a change of model. The files a start writes are the
//! business of the agents' own crates, so a start that writes any is left out here.

use indexmap::IndexMap;
use kangentic_accounts::service::ResolvedAccount;
use kangentic_agent_common::Platform;
use kangentic_agent_core::adapter::{SettingsChangeSpec, SpawnCommandOptions};
use kangentic_port_fixtures::load;
use kangentic_shared_types::{AgentAccountKind, PermissionMode};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::computer::Computer;

/// The options of a recorded start. One this does not know fails the test.
fn options_of(start: IndexMap<String, Value>) -> SpawnCommandOptions {
    fn read<T: DeserializeOwned>(value: Value) -> T {
        serde_json::from_value(value).expect("a value of the option's type")
    }
    let mut options =
        SpawnCommandOptions::new("/opt/agent", "t1", "/work", PermissionMode::Default);
    options.shell = Some("bash".to_owned());
    for (name, value) in start {
        match name.as_str() {
            "prompt" => options.prompt = read(value),
            "nonInteractive" => options.non_interactive = read(value),
            "permissionMode" => options.permission_mode = read(value),
            "bypassAvailable" => options.bypass_available = read(value),
            "sessionId" => options.session_id = read(value),
            "resume" => options.resume = read(value),
            "keepSessionPermissionMode" => options.keep_session_permission_mode = read(value),
            "model" => options.model = read(value),
            "effort" => options.effort = read(value),
            "shell" => options.shell = read(value),
            "readOnly" => options.read_only = read(value),
            "readableDirectories" => options.readable_directories = read(value),
            "systemPrompt" => options.system_prompt = read(value),
            "sessionStartContext" => options.session_start_context = read(value),
            "editFolders" => options.edit_folders = read(value),
            "skipBypassWarning" => options.skip_bypass_warning = read(value),
            "projectRoot" => options.project_root = read(value),
            "ptySessionId" => options.pty_session_id = read(value),
            "taskProcessTag" => options.task_process_tag = read(value),
            "browserAutomationEnabled" => options.browser_automation_enabled = read(value),
            "mcpServerEnabled" => options.mcp_server_enabled = read(value),
            "mcpServerUrl" => options.mcp_server_url = read(value),
            "mcpServerToken" => options.mcp_server_token = read(value),
            "executionTarget" => options.execution_target = read(value),
            "launchOptions" => options.launch_options = read(value),
            "account" => {
                let env: IndexMap<String, String> = read(value["env"].clone());
                options.account = Some(ResolvedAccount {
                    id: read(value["id"].clone()),
                    agent: read(value["agent"].clone()),
                    kind: AgentAccountKind::Folder.into(),
                    env: env.into_iter().collect(),
                });
            }
            other => unreachable!("no such option: {other}"),
        }
    }
    options
}

/// What the recording has under `name`, for each of its cases.
fn recorded(text: &str) -> Vec<Value> {
    let recording: Value = serde_json::from_str(text).expect("a recording");
    recording["cases"].as_array().expect("cases").clone()
}

#[test]
fn every_agent_starts_as_the_original_starts_it() {
    let computer = Computer::on(Platform::Linux);
    let mut differences = Vec::new();
    let mut compared = 0;
    for case in recorded(include_str!("../../fixtures/adapter-commands.json")) {
        let name = case["input"][0].as_str().expect("a name").to_owned();
        let start: IndexMap<String, Value> =
            serde_json::from_value(case["input"][1].clone()).expect("a start");
        // Kimi had no Node.js to run the original's hooks with, and got no tools.
        let has_other_tools = name == "kimi" && start.contains_key("mcpServerUrl");
        // Grok's crate takes only a mode it knows. A test below says what another word gets.
        let is_grok_with_new_mode =
            name == "grok" && start.get("permissionMode") == Some(&json!("newer"));
        if case["files"] != case["filesAfter"] || has_other_tools || is_grok_with_new_mode {
            continue;
        }
        compared += 1;
        let adapter = computer.agents.get_or_throw(&name).expect("an agent");
        let shown = json!(start);
        let options = options_of(start);
        let answer = adapter.build_command(&options).and_then(|command| {
            let model = adapter
                .configured_model_from_command(&command)
                .map(|model| json!({ "id": model.id, "displayName": model.display_name }));
            let variables = adapter.build_env(&options)?;
            Ok(json!({ "command": command, "variables": variables, "model": model }))
        });
        let (original, port) = match answer {
            // The text of a crash is V8's own.
            Err(_) if case["threw"].is_string() => continue,
            Err(error) => (case["output"].clone(), json!(error.to_string())),
            Ok(answer) => (case.get("output").unwrap_or(&case["threw"]).clone(), answer),
        };
        if original != computer.without_home(&port) {
            differences.push(format!(
                "{name} {shown}\n  original {original}\n  here     {port}"
            ));
        }
    }
    assert!(compared > 700, "{compared} starts are too few");
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// A board file can hold any word as the mode of a column. One that is no mode goes to Grok as `default`.
#[test]
fn grok_never_gets_a_mode_that_the_app_does_not_know() {
    let computer = Computer::on(Platform::Linux);
    let grok = computer.agents.get_or_throw("grok").expect("an agent");
    let command_of = |mode: &str| {
        let start = IndexMap::from([("permissionMode".to_owned(), json!(mode))]);
        let command = grok.build_command(&options_of(start));
        command.unwrap_or_else(|error| unreachable!("{mode}: {error}"))
    };
    for word in [
        "newer",
        "",
        "plan; echo in",
        "plan\necho in",
        "BypassPermissions",
    ] {
        assert_eq!(command_of(word), "/opt/agent --permission-mode default");
    }
    assert_eq!(command_of("plan"), "/opt/agent --permission-mode plan");
}

#[test]
fn a_change_of_model_is_typed_as_the_original_types_it() {
    let computer = Computer::new();
    for case in load(env!("CARGO_MANIFEST_DIR"), "adapter-injections") {
        let adapter = computer.agents.get_or_throw(&case.argument::<String>(0));
        let change = SettingsChangeSpec {
            model: case.argument(1),
            model_changed: case.argument(2),
            effort: case.argument(3),
            effort_changed: case.argument(4),
        };
        case.assert_returns(&adapter.expect("an agent").injection_sequence(&change));
    }
}
