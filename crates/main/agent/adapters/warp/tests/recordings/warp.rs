//! Oz, the command line of Warp.

use std::io::ErrorKind;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::exec_version::VersionLaunch;
use kangentic_agent_warp::WarpAdapter;
use kangentic_agent_warp::adapter::SpawnCommandOptions;
use kangentic_agent_warp::startup_failure::identify_warp_user_setup_failure;
use kangentic_agent_warp::version_detector::*;
use kangentic_agent_warp::warp_adapter::{WARP, configured_model_from_command};
use serde_json::{Value, json};

use crate::computer::target_of;
use crate::fake_disk::FakeDisk;
use crate::outside::{Answer, Outside, Warnings};
use crate::{Computer, assert_constant, each_case};

fn warp_on(computer: &Computer, outside: &Outside) -> WarpAdapter {
    WarpAdapter::new(computer.machine.clone(), outside.services(computer))
}

fn warp(computer: &Computer) -> WarpAdapter {
    warp_on(computer, &Outside::silent(computer.machine.platform))
}

/// The model as the original answers it, which has the id as its label too.
fn model(command: &str) -> Value {
    configured_model_from_command(command)
        .map_or(Value::Null, |id| json!({ "id": id, "displayName": id }))
}

fn launch(launch: Option<VersionLaunch>) -> Value {
    launch.map_or(
        Value::Null,
        |VersionLaunch { file, env }| json!({ "file": file, "env": env }),
    )
}

#[test]
fn says_what_oz_can_do() {
    assert_constant("warp-declaration", &WARP);
    let adapter = warp(&Computer::with(FakeDisk::default(), Platform::Linux));
    let first_outputs = ["", "x", " "].map(|output| adapter.detect_first_output(output));
    let telemetry = adapter.live_telemetry_unsupported();
    let texts = json!({ "telemetry": telemetry, "firstOutputs": first_outputs });
    assert_constant("warp-texts", &texts);
    assert_constant("warp-capabilities", &adapter.capabilities());
    assert_eq!(adapter.accounts().key_env_vars, ["WARP_API_KEY"]);
}

#[test]
fn reads_what_oz_prints() {
    each_case("warp-version", |case| {
        case.assert_returns(&parse_warp_version(&case.argument::<String>(0)));
    });
    each_case("warp-setup-failure", |case| {
        case.assert_returns(&identify_warp_user_setup_failure(
            &case.argument::<String>(0),
        ));
    });
    each_case("warp-model-of-command", |case| {
        case.assert_returns(&model(&case.argument::<String>(0)));
    });
}

#[test]
fn reads_the_script_that_starts_oz() {
    each_case("warp-shim", |case| {
        let (text, folder): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&launch(parse_warp_cli_shim(
            &text,
            &folder,
            &case.argument(2),
        )));
    });
    each_case("warp-version-launch", |case| {
        let machine = Computer::with(FakeDisk::of(case), Platform::Windows).machine;
        case.assert_returns(&launch(warp_version_launch(
            &machine,
            &case.argument::<String>(0),
        )));
    });
    let machine = Computer::with(FakeDisk::default(), Platform::Linux).machine;
    assert_eq!(warp_version_launch(&machine, "/usr/bin/oz.exe"), None);
}

#[test]
fn builds_the_command_of_a_run() {
    for (fixture, platform) in [
        ("warp-command-linux", Platform::Linux),
        ("warp-command-win32", Platform::Windows),
        ("warp-command-wsl", Platform::Windows),
        ("warp-command-ssh", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::with(FakeDisk::of(case), platform);
            let mut options: SpawnCommandOptions = case.argument(0);
            if fixture.ends_with("-wsl") || fixture.ends_with("-ssh") {
                options.cli_target = target_of(case, 1);
            }
            let command = warp(&computer).build_command(&options).unwrap();
            case.assert_returns(&(&command, model(&command)));
            case.assert_files(&computer.disk.files());
        });
    }
}

fn session(session_file: Option<&str>) -> SpawnCommandOptions {
    let options = json!({
        "agentPath": "/usr/bin/oz", "taskId": "task-1", "cwd": "/work", "permissionMode": "default",
        "mcpServerUrl": "http://x", "mcpServerToken": "x", "eventsOutputPath": session_file,
    });
    serde_json::from_value(options).unwrap()
}

/// The command names the file, so Oz must not start without it.
#[test]
fn does_not_start_without_its_server_file() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let adapter = warp(&computer);
    computer
        .disk
        .fail("write", "/s/1/mcp.json", ErrorKind::PermissionDenied);
    let failure = adapter.build_command(&session(Some("/s/1/events.jsonl")));
    assert_eq!(failure.unwrap_err().kind(), ErrorKind::PermissionDenied);

    let warnings = Warnings::listen();
    let command = adapter.build_command(&session(None)).unwrap();
    assert_eq!(command, "/usr/bin/oz agent run -C /work --name task-1");
    assert_eq!(
        warnings.all(),
        [
            "[warp] MCP server enabled but no session directory to write mcp.json into - skipping MCP wiring"
        ]
    );
}

/// Red without the launch: through `cmd` the script prints nothing.
#[tokio::test(start_paused = true)]
async fn asks_the_program_behind_the_script_for_its_version() {
    let shim = "set \"WARP_CLI_MODE=1\"\r\n\"%~dp0warp.exe\" %*\r\n";
    let computer = Computer::with(FakeDisk::default(), Platform::Windows);
    computer.disk.put(r"C:\Warp\oz.cmd", shim);
    computer.disk.put(r"C:\Warp\warp.exe", "");
    let printed = "Warp version: Some(\"v0.2026\")\n";
    let outside = Outside::answering(Platform::Windows, move |_| Answer::prints(printed));
    let adapter = warp_on(&computer, &outside);
    let info = adapter
        .detect(Some(r"C:\Warp\oz.cmd"), DetectOptions::default())
        .await;
    assert_eq!(info.version.as_deref(), Some("v0.2026"));
    assert_eq!(
        outside.runs.lines(),
        [r#"C:\Warp\warp.exe ["dump-debug-info"]"#]
    );
}
