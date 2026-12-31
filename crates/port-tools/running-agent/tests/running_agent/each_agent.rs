//! Each agent that the original's end to end tests do not run whole: it starts, the commands that the app gave it as
//! hooks tell of a turn, and it is paused and goes on with its conversation. Those tests write the event lines
//! themselves or have no case for the agent, and the port's hooks start another program than the original's.
//!
//! The mocks run no hook, so the test runs each command the way the agent does: with what the agent was started with,
//! and a payload in the shape that `tests/fixtures/*-hooks` recorded or the agent's documentation gives. The events that
//! have to arrive are those of each `hook-manager.ts` of 0.74.0.

use std::collections::HashMap;
use std::io::Write as _;

use kangentic_artifact_viewer::bridge::messages::sessions;

use super::*;

/// One start of the agent in a terminal.
#[derive(serde::Deserialize)]
struct Start {
    args: Vec<String>,
    env: HashMap<String, String>,
}

/// An agent's hooks that tell of a turn: the names it has for them, and what it says to each.
struct Turn {
    /// The file with the hooks: in the project, or in the session's own folder.
    file: HooksIn,
    prompt: (&'static str, Value),
    tool: (&'static str, Value),
    stop: (&'static str, Value),
}

enum HooksIn {
    Project(&'static str),
    Session(&'static str),
    /// Each is an argument of the command.
    Arguments,
    /// The handlers of a plugin that a variable of the start names. A payload is a list of calls, each a handler's name
    /// and what it is given.
    Plugin(&'static str),
}

/// Loads a plugin as OpenCode does, and calls its handlers. Its shell runs it, so it holds no single quote.
const PLUGIN_CALLS: &str = r#"
const { plugin } = JSON.parse(process.env[process.argv[1]]);
const [start] = Object.values(await import(plugin[0]));
const handlers = await start({});
let calls = "";
for await (const part of process.stdin) calls += part;
for (const [handler, ...given] of JSON.parse(calls)) await handlers[handler](...given);
"#;

/// Stands before a mock: writes each start down, and answers what the mocks do not, which is Codex's questions about its
/// hooks, Cursor's `create-chat` and Kilo's version. Kilo has no mock, and takes the options of OpenCode's.
pub(super) fn write_mock(folder: &Path, name: &str) -> PathBuf {
    let plays = if name == "kilo" { "opencode" } else { name };
    let mock = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../../tests/fixtures/mock-{plays}.js"));
    let (mock, starts, is_kilo) = (json!(mock), json!(folder.join(STARTS)), name == "kilo");
    let text = format!(
        r"#!/usr/bin/env node
const args = process.argv.slice(2);
if (args[0] === 'app-server') {{
  const hooks = args.filter((one) => one.startsWith('hooks.')).map((one, at) => {{
    const [, command, timeout] = /command='([^']*)',timeout=(\d+)/.exec(one);
    return {{ key: 'hook-' + at, command, timeoutSec: Number(timeout), source: 'sessionFlags', currentHash: 'sha256:' + 'a'.repeat(64) }};
  }});
  require('node:readline').createInterface({{ input: process.stdin }}).on('line', (line) => {{
    const {{ id, method }} = JSON.parse(line);
    if (id === undefined) return;
    const answers = {{ initialize: {{}}, 'hooks/list': {{ data: [{{ hooks, errors: [], warnings: [] }}] }} }};
    const answer = answers[method] ? {{ result: answers[method] }} : {{ error: {{ message: 'not known' }} }};
    console.log(JSON.stringify({{ id, ...answer }}));
  }});
}} else if (args[0] === 'create-chat') {{
  console.log(require('node:crypto').randomUUID());
}} else if ({is_kilo} && args.includes('--version')) {{
  console.log('7.8.40');
}} else {{
  if (process.stdin.isTTY) require('node:fs').appendFileSync({starts}, JSON.stringify({{ args, env: process.env }}) + '\n');
  require({mock});
}}
"
    );
    let agent = folder.join(format!("{name}.js"));
    fs::write(&agent, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&agent, fs::Permissions::from_mode(0o755)).unwrap();
    }
    agent
}

fn starts(core: &AgentRun) -> Vec<Start> {
    let starts = fs::read_to_string(core.folder.path().join(STARTS)).unwrap_or_default();
    // The last line can be half written.
    let starts = starts
        .lines()
        .map_while(|line| serde_json::from_str(line).ok());
    starts.collect()
}

/// The conversation that a start names after `option`, in one word with it or in the next.
fn conversation_of(args: &[String], option: &str) -> Option<String> {
    let at = args.iter().position(|one| one.starts_with(option))?;
    let named = args[at].split_once('=').map(|(_, id)| id.to_owned());
    named.or_else(|| args.get(at + 1).cloned())
}

/// The commands under a name, wherever the agent's file has it.
pub(super) fn commands_of(hooks: &Value, name: &str) -> Vec<String> {
    fn commands(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(members) => {
                found.extend(
                    members
                        .get("command")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                );
                members.values().for_each(|member| commands(member, found));
            }
            Value::Array(members) => members.iter().for_each(|member| commands(member, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    match hooks {
        Value::Object(members) => {
            for (key, member) in members {
                if key == name {
                    commands(member, &mut found);
                } else {
                    found.extend(commands_of(member, name));
                }
            }
        }
        Value::Array(members) => {
            found.extend(members.iter().flat_map(|member| commands_of(member, name)))
        }
        _ => {}
    }
    found
}

impl Turn {
    fn commands(&self, project: &Path, start: &Start, name: &str) -> Vec<String> {
        let file = match self.file {
            HooksIn::Project(file) => project.join(file),
            HooksIn::Session(file) => {
                let mut sessions = fs::read_dir(project.join(".kangentic/sessions")).unwrap();
                sessions.next().unwrap().unwrap().path().join(file)
            }
            HooksIn::Arguments => {
                let start_of = format!("hooks.{name}=");
                let given = start.args.iter().filter(|one| one.starts_with(&start_of));
                let command = |one: &String| {
                    let (_, rest) = one.split_once("command='").unwrap();
                    rest.split_once('\'').unwrap().0.to_owned()
                };
                return given.map(command).collect();
            }
            HooksIn::Plugin(variable) => {
                return vec![format!(
                    "node --input-type=module -e '{PLUGIN_CALLS}' {variable}"
                )];
            }
        };
        let text =
            fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        commands_of(&serde_json::from_str(&text).unwrap(), name)
    }
}

/// Runs a hook's commands and gives back what they wrote, for the message of a test that fails.
fn run_hook(
    agent: &str,
    project: &Path,
    start: &Start,
    commands: &[String],
    payload: &str,
) -> String {
    let mut said = String::new();
    for command in commands {
        let mut process = if agent == "antigravity" {
            // It splits a command at its spaces, and runs it in `.agents` with no shell.
            let folder = project.join(".agents");
            let mut words = command.split(' ');
            let mut process = Command::new(folder.join(words.next().unwrap()));
            process.args(words).current_dir(folder);
            process
        } else {
            let mut process = Command::new("sh");
            process.args(["-c", command]).current_dir(project);
            process
        };
        let process = process
            .env_clear()
            .envs(&start.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut process = process.unwrap_or_else(|error| panic!("{command}: {error}"));
        // A command that reads nothing can be gone already.
        let _ = process.stdin.take().unwrap().write_all(payload.as_bytes());
        let output = process.wait_with_output().unwrap();
        said += &format!("{command}\n{output:?}\n");
    }
    said
}

/// The conversation of every payload here, where the agent's start named none.
const CONVERSATION: &str = "00000000-0000-4000-8000-000000000000";

/// Puts the app's plugins where the core looks from the folder it runs in. What it finds beside its program depends on
/// where that was built.
fn put_plugins(folder: &Path) {
    const PLUGINS: &str = "crates/main/agent/adapters/opencode/plugin";
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let place = folder.join("data").join(PLUGINS);
    fs::create_dir_all(&place).unwrap();
    for plugin in ["kangentic-activity.mjs", "kangentic-activity-v2.mjs"] {
        fs::copy(checkout.join(PLUGINS).join(plugin), place.join(plugin)).unwrap();
    }
}

/// Runs an agent from its start until it has come back from Done. `goes_on` is what its command then holds. When the
/// first start holds it too, both have to name one conversation.
async fn runs_whole(agent: &str, turn: Option<Turn>, goes_on: Option<&str>) {
    let test_box = TestBox::here().unwrap();
    let begin = |folder: &Path, _: &Path| {
        put_plugins(folder);
        write_mock(folder, agent)
    };
    let mut core = AgentRun::begin_as(test_box, agent, begin).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let asked = json!({ "id": project.id, "agentName": agent });
    core.send::<projects::SetDefaultAgent>(asked).await;
    let folder = PathBuf::from(&project.path);

    let task = core.working_task().await;
    until("the agent starts", LIMIT, || !starts(&core).is_empty()).await;
    let start = starts(&core).remove(0);
    let session = async || {
        let sessions = core.send::<sessions::List>(json!({})).await;
        let sessions = serde_json::to_value(sessions).unwrap();
        let sessions = sessions.as_array().unwrap().iter();
        let mut running = sessions.filter(|one| one["status"] == json!("running"));
        running
            .next()
            .map(|one| one["id"].as_str().unwrap().to_owned())
    };
    let id = session().await.unwrap();
    let begun = goes_on.and_then(|option| conversation_of(&start.args, option));
    let is_now = async |expected: &str| {
        let looking = async {
            loop {
                let activity = core
                    .send::<sessions::GetActivity>(json!({ "projectId": null }))
                    .await;
                let activity = serde_json::to_value(activity).unwrap()[&id].clone();
                if activity == json!(expected) {
                    break;
                }
                sleep(Duration::from_millis(100)).await;
            }
        };
        let seen = timeout(LIMIT, looking).await;
        assert!(seen.is_ok(), "{agent} is never {expected}");
    };
    if turn.is_none() {
        // Its prompt, or its silence, says so.
        is_now("idle").await;
    }

    if let Some(turn) = turn {
        // Silence says nothing of an agent whose history file is read, so its first turn ends with the hook too.
        let steps = [
            (&turn.stop, "idle", "idle"),
            (&turn.prompt, "prompt", "thinking"),
            (&turn.tool, "tool_start", "thinking"),
            (&turn.stop, "idle", "idle"),
        ];
        for ((name, payload), event, activity) in steps {
            let commands = turn.commands(&folder, &start, name);
            assert!(
                !commands.is_empty(),
                "{agent} has no hook {name}: {:?}",
                start.args
            );
            let tool = (event == "tool_start").then(|| turn.tool_name());
            // An earlier turn has events of the same kind.
            let count = async || {
                let events = core
                    .send::<sessions::GetEvents>(json!({ "sessionId": id }))
                    .await;
                let events = serde_json::to_value(events).unwrap();
                let events = events.as_array().unwrap().iter();
                let same = events.filter(|one| {
                    one["type"] == json!(event)
                        && tool.as_ref().is_none_or(|tool| one["tool"] == *tool)
                });
                same.count()
            };
            let before = count().await;
            // An agent tells its hooks of the conversation that it was started with.
            let mut payload = payload.to_string();
            if let Some(begun) = &begun {
                payload = payload.replace(CONVERSATION, begun);
            }
            let said = run_hook(agent, &folder, &start, &commands, &payload);
            let arriving = async {
                while count().await <= before {
                    sleep(Duration::from_millis(100)).await;
                }
            };
            let arrived = timeout(LIMIT, arriving).await;
            assert!(arrived.is_ok(), "{agent}: {event} never comes after {said}");
            is_now(activity).await;
        }
    }

    let to = async |column: &str| {
        let input = json!({ "taskId": task.id, "targetSwimlaneId": core.column(column).await });
        core.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
            .await;
    };
    to("Done").await;
    let ending = async {
        while session().await.is_some() {
            sleep(Duration::from_millis(200)).await;
        }
    };
    assert!(timeout(LIMIT, ending).await.is_ok(), "{agent} never ends");
    to("Executing").await;
    until("the agent is back", LIMIT, || starts(&core).len() == 2).await;
    let back = starts(&core).remove(1).args;
    if let Some(goes_on) = goes_on {
        assert!(
            back.iter().any(|one| one.starts_with(goes_on)),
            "{agent}: {back:?}"
        );
        if begun.is_some() {
            assert_eq!(conversation_of(&back, goes_on), begun, "{agent}: {back:?}");
        }
    }
    core.finish_run().await;
}

impl Turn {
    /// The name of the tool, where the agent says it.
    fn tool_name(&self) -> Value {
        let payload = &self.tool.1;
        let places = [
            &payload["tool_name"],
            &payload["toolName"],
            &payload["toolCall"]["name"],
            &payload[0][1]["tool"],
        ];
        places
            .into_iter()
            .find(|name| name.is_string())
            .unwrap()
            .clone()
    }
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn aider_runs_whole() {
    runs_whole("aider", None, Some("--restore-chat-history")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn ollama_runs_whole() {
    // It keeps no conversation.
    runs_whole("ollama", None, None).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn goose_runs_whole() {
    let tool = json!({
        "event": "PreToolUse", "session_id": "s", "tool_name": "shell",
        "tool_input": { "command": "ls" }, "tool_call_id": "call_2",
    });
    let turn = Turn {
        file: HooksIn::Project(".agents/plugins/kangentic-goose/hooks/hooks.json"),
        prompt: (
            "UserPromptSubmit",
            json!({ "event": "UserPromptSubmit", "session_id": "s", "message": "go on" }),
        ),
        tool: ("PreToolUse", tool),
        stop: ("Stop", json!({ "event": "Stop", "session_id": "s" })),
    };
    runs_whole("goose", Some(turn), Some("-r")).await;
}

/// What Gemini, Qwen, Droid and Codex say to a hook.
fn payload(event: &str, more: Value) -> Value {
    let mut payload = json!({ "session_id": CONVERSATION, "hook_event_name": event });
    let more: serde_json::Map<String, Value> = serde_json::from_value(more).unwrap();
    payload.as_object_mut().unwrap().extend(more);
    payload
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn gemini_runs_whole() {
    let tool = json!({ "tool_name": "read_file", "tool_input": { "file_path": "a.ts" } });
    let turn = Turn {
        file: HooksIn::Project(".gemini/settings.json"),
        prompt: (
            "BeforeAgent",
            payload("BeforeAgent", json!({ "prompt": "go on" })),
        ),
        tool: ("BeforeTool", payload("BeforeTool", tool)),
        stop: ("AfterAgent", payload("AfterAgent", json!({}))),
    };
    runs_whole("gemini", Some(turn), Some("--resume")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn qwen_runs_whole() {
    let tool = json!({ "tool_name": "run_shell_command", "tool_input": { "command": "ls" }, "tool_use_id": "t" });
    let turn = Turn {
        file: HooksIn::Project(".qwen/settings.json"),
        prompt: (
            "UserPromptSubmit",
            payload("UserPromptSubmit", json!({ "prompt": "go on" })),
        ),
        tool: ("PreToolUse", payload("PreToolUse", tool)),
        stop: (
            "Stop",
            payload("Stop", json!({ "stop_hook_active": false })),
        ),
    };
    runs_whole("qwen", Some(turn), Some("--resume")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn droid_runs_whole() {
    let tool = json!({ "tool_name": "Execute", "tool_input": { "command": "ls" } });
    let turn = Turn {
        file: HooksIn::Session("droid-settings.json"),
        prompt: (
            "UserPromptSubmit",
            payload("UserPromptSubmit", json!({ "prompt": "go on" })),
        ),
        tool: ("PreToolUse", payload("PreToolUse", tool)),
        stop: (
            "Stop",
            payload("Stop", json!({ "stop_hook_active": false })),
        ),
    };
    runs_whole("droid", Some(turn), Some("--resume")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn codex_runs_whole() {
    let tool =
        json!({ "tool_name": "Bash", "tool_input": { "command": "ls" }, "tool_use_id": "t" });
    let turn = Turn {
        file: HooksIn::Arguments,
        prompt: (
            "UserPromptSubmit",
            payload("UserPromptSubmit", json!({ "prompt": "go on" })),
        ),
        tool: ("PreToolUse", payload("PreToolUse", tool)),
        stop: (
            "Stop",
            payload("Stop", json!({ "stop_hook_active": false })),
        ),
    };
    runs_whole("codex", Some(turn), Some("resume")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn copilot_runs_whole() {
    let said = |more: Value| {
        let mut payload = json!({ "sessionId": CONVERSATION, "timestamp": 1 });
        let more: serde_json::Map<String, Value> = serde_json::from_value(more).unwrap();
        payload.as_object_mut().unwrap().extend(more);
        payload
    };
    let turn = Turn {
        file: HooksIn::Session("copilot-config/hooks/kangentic.json"),
        prompt: ("userPromptSubmitted", said(json!({ "prompt": "go on" }))),
        tool: (
            "preToolUse",
            said(json!({ "toolName": "view", "toolArgs": { "path": "README.md" } })),
        ),
        stop: ("agentStop", said(json!({ "stopReason": "end_turn" }))),
    };
    // The same words start a new conversation and go on with one.
    runs_whole("copilot", Some(turn), Some("--session-id")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn cursor_runs_whole() {
    let tool =
        json!({ "tool_name": "Shell", "tool_input": { "command": "ls" }, "tool_use_id": "abc123" });
    let turn = Turn {
        file: HooksIn::Project(".cursor/hooks.json"),
        prompt: (
            "beforeSubmitPrompt",
            json!({ "prompt": "go on", "attachments": [] }),
        ),
        tool: ("preToolUse", tool),
        stop: ("stop", json!({ "status": "completed", "loop_count": 0 })),
    };
    runs_whole("cursor", Some(turn), Some("--resume=")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn antigravity_runs_whole() {
    let said = |more: Value| {
        let id = "00000000-0000-0000-0000-000000000000";
        let mut payload = json!({ "conversationId": id, "rootConversationId": id });
        let more: serde_json::Map<String, Value> = serde_json::from_value(more).unwrap();
        payload.as_object_mut().unwrap().extend(more);
        payload
    };
    let tool = json!({ "toolCall": { "id": "t", "name": "run_command", "args": { "CommandLine": "ls" } } });
    let turn = Turn {
        file: HooksIn::Project(".agents/hooks.json"),
        prompt: (
            "PreInvocation",
            said(json!({ "invocationNum": 0, "lastUserInput": "go on" })),
        ),
        tool: ("PreToolUse", said(tool)),
        stop: ("Stop", said(json!({ "fullyIdle": true }))),
    };
    runs_whole("antigravity", Some(turn), Some("--conversation")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn grok_runs_whole() {
    let said = |event: &str, more: Value| {
        let mut payload = json!({ "sessionId": CONVERSATION, "hookEventName": event });
        let more: serde_json::Map<String, Value> = serde_json::from_value(more).unwrap();
        payload.as_object_mut().unwrap().extend(more);
        payload
    };
    let tool = json!({ "toolName": "read_file", "toolUseId": "t", "toolInput": { "target_file": "a.ts" } });
    let ends = json!({ "reason": "end_turn", "stopHookActive": false });
    let turn = Turn {
        file: HooksIn::Project(".grok/hooks/kangentic.json"),
        prompt: (
            "UserPromptSubmit",
            said("user_prompt_submit", json!({ "prompt": "go on" })),
        ),
        tool: ("PreToolUse", said("pre_tool_use", tool)),
        stop: ("Stop", said("stop", ends)),
    };
    runs_whole("grok", Some(turn), Some("--resume")).await;
}

/// The turn of the two agents that load the app's plugin.
fn plugin_turn(variable: &'static str) -> Turn {
    let id = "ses_2349b5c91ffeKd6qajuUTR4clq";
    let event = |kind: &str, properties: Value| json!(["event", { "event": { "type": kind, "properties": properties } }]);
    let asked = json!({ "tool": "bash", "sessionID": id, "callID": "call_1" });
    Turn {
        file: HooksIn::Plugin(variable),
        prompt: (
            "chat.message",
            json!([
                event("session.created", json!({ "info": { "id": id } })),
                ["chat.message", { "sessionID": id, "agent": "build" }],
            ]),
        ),
        tool: (
            "tool.execute.before",
            json!([["tool.execute.before", asked, { "args": { "command": "ls" } }]]),
        ),
        stop: (
            "session.idle",
            json!([event("session.idle", json!({ "sessionID": id }))]),
        ),
    }
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn opencode_runs_whole() {
    let turn = plugin_turn("OPENCODE_CONFIG_CONTENT");
    runs_whole("opencode", Some(turn), Some("--session")).await;
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn kilo_runs_whole() {
    let turn = plugin_turn("KILO_CONFIG_CONTENT");
    runs_whole("kilo", Some(turn), Some("--session")).await;
}
