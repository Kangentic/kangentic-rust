use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, CliTarget, place_from_stored, target_of_place,
};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_opencode::opencode::*;
use kangentic_agent_opencode::spawn::SpawnOptions;
use kangentic_shared_types::{
    Number, OrUnknown, PermissionMode, ResolvedExecutionTarget, StoredCliTarget,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::bench::{Bench, distro_target};
use crate::load;
use crate::support::Cleanup;

#[test]
fn reads_a_version() {
    for case in load("opencode-versions") {
        let version: Option<String> = case.argument(0);
        let version = version.as_deref();
        case.assert_returns(&json!([
            open_code_major_version(version),
            is_open_code_v2(version),
            open_code_spawn_wires_v2(version),
            open_code_supports_auto_approve(version),
            open_code_takes_new_session_id(version),
            open_code_has_server_flag(version),
            open_code_has_archived_run(version),
        ]));
    }
}

#[test]
fn makes_session_ids() {
    let ids = OpenCodeSessionIds::default();
    for case in load("opencode-session-ids") {
        let times: Vec<u64> = case.argument(0);
        let starts = times
            .iter()
            .map(|time| ids.mint(*time).unwrap()[..16].to_owned());
        case.assert_returns(&starts.collect::<Vec<_>>());
    }
}

#[test]
fn reads_the_status_file() {
    for case in load("opencode-status") {
        case.assert_returns(&parse_open_code_status(&case.argument::<String>(0)));
    }
}

#[test]
fn reads_an_answer() {
    for case in load("opencode-answer-lines") {
        let line: String = case.argument(0);
        let events: Vec<_> = open_code_answer_events(&line).into_iter().collect();
        case.assert_returns(&json!([events, open_code_session_id(&line)]));
    }
    for case in load("opencode-answers") {
        case.assert_result(&extract_open_code_answer(&case.argument::<String>(0)));
    }
}

#[test]
fn says_why_it_did_not_start() {
    for case in load("opencode-endings") {
        let output: String = case.argument(0);
        case.assert_returns(&json!([
            describe_open_code_startup_failure(&output),
            identify_open_code_user_setup_failure(&output),
        ]));
    }
}

/// `opencode-startup-failure.test.ts`, with the help a real OpenCode 1 printed.
#[test]
fn knows_the_help_of_a_real_open_code_1() {
    let help = include_str!(
        "../../../../../../../tests/fixtures/opencode-1.18.31-standalone-rejected.txt"
    );
    let help = help.replace("\r\n", "\n");
    let ring = |command: &str, printed: &str| {
        let printed = printed.replace('\n', "\r\n");
        format!(
            "PS C:\\Users\\dev\\project> {command}\r\n{printed}\r\nPS C:\\Users\\dev\\project> "
        )
    };
    let narrow: Vec<String> = help
        .split('\n')
        .flat_map(|line| {
            let line: Vec<char> = line.chars().collect();
            let rows: Vec<String> = line.chunks(80).map(String::from_iter).collect();
            if rows.is_empty() {
                vec![String::new()]
            } else {
                rows
            }
        })
        .collect();
    let colored = format!("\x1b[90m{}\x1b[0m", narrow.join("\n"));
    let described =
        |command, printed: &str| describe_open_code_startup_failure(&ring(command, printed));
    let standalone = "opencode --standalone --prompt \"fix the bug\"";
    assert_eq!(described(standalone, &help), Some(OPENCODE_1_STARTED_AS_2));
    assert_eq!(
        described(standalone, &colored),
        Some(OPENCODE_1_STARTED_AS_2)
    );
    assert_eq!(
        described("opencode --agent build --no-such-option", &help),
        None
    );
}

#[test]
fn cleans_a_terminal() {
    for case in load("opencode-cleanup") {
        case.assert_returns(&clean_open_code_transcript(
            &case.argument::<String>(0),
            &Cleanup,
        ));
    }
}

#[test]
fn reads_messages() {
    for case in load("opencode-v2-rows") {
        let rows: Vec<OpenCodeV2MessageRow> = case.argument(0);
        let parts = group_open_code_v2_parts(case.argument::<Vec<OpenCodeV2PartRow>>(1));
        let folded = open_code_v2_row_entries(&rows, &parts);
        let entries = map_open_code_remote_entries(&folded, Number::ZERO);
        case.assert_returns(&json!({ "folded": folded, "entries": entries }));
    }
    for case in load("opencode-v1-rows") {
        let messages: Vec<OpenCodeMessageRow> = case.argument(0);
        let parts: Vec<OpenCodePartRow> = case.argument(1);
        case.assert_returns(&map_open_code_rows(&messages, &parts));
    }
    for case in load("opencode-remote-entries") {
        // A server's `null` message is left out where its answer is read.
        let messages: Vec<Value> = case.argument(0);
        let messages: Vec<OpenCodeRemoteMessageEntry> = messages
            .into_iter()
            .filter(|message| message["info"].is_object())
            .map(|message| serde_json::from_value(message).unwrap())
            .collect();
        // 2026-12-24T03:00:00.000Z
        let now = Number::new(1_798_081_200_000.0);
        case.assert_returns(&map_open_code_remote_entries(&messages, now));
    }
    for case in load("opencode-created-ms") {
        let data: Map<String, Value> = case.argument(0);
        case.assert_returns(&open_code_v2_created_ms(&data, case.argument(1)));
    }
}

#[test]
fn reads_a_model() {
    for case in load("opencode-model-selection") {
        let effort: Option<String> = case.argument(1);
        let model: String = case.argument(0);
        case.assert_returns(&open_code_v2_model_selection(&model, effort.as_deref()));
    }
    for case in load("opencode-model-from-command") {
        case.assert_returns(&open_code_model_from_command(&case.argument::<String>(0)));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Launch {
    opencode_path: String,
    cwd: String,
    cli_version: Option<String>,
    permission_mode: Option<OrUnknown<PermissionMode>>,
    prompt: Option<String>,
    session_id: Option<String>,
    #[serde(default)]
    resume: bool,
    shell: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    events_output_path: Option<String>,
    execution_target: Option<ResolvedExecutionTarget>,
    mcp_server_enabled: Option<bool>,
    mcp_server_url: Option<String>,
    mcp_server_token: Option<String>,
    /// Where the CLI is, when that is not this computer.
    stored: Option<StoredCliTarget>,
}

impl Launch {
    fn options(&self) -> SpawnOptions<'_> {
        let mut options = SpawnOptions::new(&self.opencode_path, &self.cwd);
        if let Some(mode) = &self.permission_mode {
            options.permission_mode = mode.clone();
        }
        SpawnOptions {
            prompt: self.prompt.as_deref(),
            session_id: self.session_id.as_deref(),
            resume: self.resume,
            shell: self.shell.as_deref(),
            model: self.model.as_deref(),
            effort: self.effort.as_deref(),
            events_output_path: self.events_output_path.as_deref(),
            execution_target: self.execution_target.as_ref(),
            mcp_server_enabled: self.mcp_server_enabled,
            mcp_server_url: self.mcp_server_url.as_deref(),
            mcp_server_token: self.mcp_server_token.as_deref(),
            ..options
        }
    }
}

pub fn builder(bench: &Bench) -> OpenCodeCommandBuilder {
    OpenCodeCommandBuilder {
        disk: bench.disk.clone(),
        platform: bench.services.platform,
        plugins: bench.services.plugins.clone(),
    }
}

fn starts_as_the_original_on(platform: Platform, recording: &str) {
    let bench = Bench::new(platform, Environment::new());
    bench
        .disk
        .put("/app/plugins/opencode/kangentic-activity.mjs", "");
    let builder = builder(&bench);
    let script =
        packaged_plugin_script(&*bench.disk, platform, &bench.services.plugins, false).unwrap();
    let plugin = activity_plugin_url(&script, None, platform).unwrap();
    for case in load(recording) {
        let launch: Launch = case.argument(0);
        let version = launch.cli_version.as_deref();
        let place = launch.stored.as_ref().and_then(place_from_stored);
        let target = place.as_ref().and_then(target_of_place);
        let whole = SpawnOptions {
            cli_target: target.as_ref(),
            ..launch.options()
        };
        let command = builder.command(
            &SpawnOptions {
                events_output_path: None,
                ..whole.clone()
            },
            version,
        );
        let env = json!(builder.env(&whole, version).unwrap())
            .to_string()
            .replace(&plugin, "PLUGIN");
        case.assert_returns(&json!({
            "command": match &command {
                Ok(command) => json!(command),
                Err(error) => json!({ "error": error.to_string() }),
            },
            "env": serde_json::from_str::<Value>(&env).unwrap(),
            "model": command.ok().as_deref().and_then(open_code_model_from_command),
        }));
    }
}

#[test]
fn starts_on_linux() {
    starts_as_the_original_on(Platform::Linux, "opencode-launch-linux");
}

#[test]
fn starts_on_windows() {
    starts_as_the_original_on(Platform::Windows, "opencode-launch-win32");
}

#[test]
fn names_the_plugin_by_its_address() {
    for (recording, platform) in [
        ("opencode-plugin-urls-linux", Platform::Linux),
        ("opencode-plugin-urls-win32", Platform::Windows),
    ] {
        for case in load(recording) {
            let script: String = case.argument(0);
            case.assert_returns(&activity_plugin_url(&script, None, platform));
        }
    }
    let target = distro_target("/home/dev/.opencode/bin/opencode");
    let url = |script| activity_plugin_url(script, Some(target.place()), Platform::Windows);
    let packaged = r"C:\Program Files\Kangentic\plugins\opencode\kangentic-activity.mjs";
    assert_eq!(
        url(packaged).as_deref(),
        Some("file:///mnt/c/Program%20Files/Kangentic/plugins/opencode/kangentic-activity.mjs")
    );
    assert_eq!(url(r"\\fileserver\apps\kangentic-activity.mjs"), None);
    assert_eq!(
        url(r"\\wsl.localhost\Debian\opt\kangentic-activity.mjs"),
        None
    );
    assert_eq!(
        url(r"\\wsl.localhost\Ubuntu\opt\kangentic-activity.mjs").as_deref(),
        Some("file:///opt/kangentic-activity.mjs")
    );
}

/// The first cases of `opencode-wsl.test.ts`: on its own network, a distro cannot reach the app's server.
#[test]
fn reaches_the_apps_tools_from_a_distro() {
    let bench = Bench::new(Platform::Windows, Environment::new());
    let builder = builder(&bench);
    let target = distro_target("/home/dev/.opencode/bin/opencode");
    let options = SpawnOptions {
        shell: Some("wsl -d Ubuntu"),
        cli_target: Some(&target),
        events_output_path: Some(r"C:\projects\my-app\.kangentic\sessions\s1\events.jsonl"),
        mcp_server_enabled: Some(true),
        mcp_server_url: Some("http://127.0.0.1:47123/mcp/project-1/session-1"),
        mcp_server_token: Some("token-0123"),
        ..SpawnOptions::new(
            r"\\wsl.localhost\Ubuntu\home\dev\opencode",
            r"C:\projects\my-app",
        )
    };
    let command = builder.command(&options, Some("1.14.25")).unwrap();
    assert_eq!(command, "/home/dev/.opencode/bin/opencode");
    let env = builder.env(&options, Some("1.14.25")).unwrap().unwrap();
    let config: Value = serde_json::from_str(&env["OPENCODE_CONFIG_CONTENT"]).unwrap();
    assert_eq!(
        config["mcp"]["kangentic"],
        json!({
            "type": "local",
            "command": [
                "sh",
                "/mnt/c/projects/my-app/.kangentic/sessions/s1/wsl-hooks/wsl-hook.sh",
                "mcp",
                "http://127.0.0.1:47123/mcp/project-1/session-1",
            ],
            "environment": { "KANGENTIC_MCP_TOKEN": "token-0123" },
            "enabled": true,
        })
    );
}

/// On a host OpenCode 1 gets a copy of the plugin too, because the app's own is not there.
#[test]
fn installs_the_plugin_for_a_host() {
    let host = serde_json::from_value(json!({
        "kind": "ssh", "hostId": "host-a", "home": "/home/dev", "shellName": "bash", "localHome": "/mirror",
        "roots": [{ "local": "/shell", "host": "/home/dev/project" }], "linuxCliPath": "opencode",
    }))
    .unwrap();
    let place = place_from_stored(&host).unwrap();
    assert!(matches!(place, CliPlace::Ssh(_)));
    let host = CliTarget::new(place, "opencode");
    let distro = distro_target("opencode");
    let on = |target| SpawnOptions {
        cli_target: target,
        events_output_path: Some("/shell/events.jsonl"),
        ..SpawnOptions::new("opencode", "/shell")
    };
    for (target, version, names) in [
        (None, Some("1.18.31"), true),
        (Some(&distro), Some("1.18.31"), true),
        (Some(&host), Some("1.18.31"), false),
        (None, Some("2.2.5"), false),
        (None, None, false),
    ] {
        let options = on(target);
        assert_eq!(
            names_activity_plugin(&options, version),
            names,
            "{version:?}"
        );
        assert_eq!(
            installs_activity_plugin(&options, version),
            !names,
            "{version:?}"
        );
    }
    let without_events = SpawnOptions {
        events_output_path: None,
        ..on(None)
    };
    assert!(!runs_activity_plugin(&without_events));
}
