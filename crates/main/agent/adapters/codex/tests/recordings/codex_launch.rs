//! What a Codex session starts with: its command, its hooks, and Codex's trust in its folder.

use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_codex::codex::capability_discovery::discover_codex_capabilities;
use kangentic_agent_codex::codex::command_builder::*;
use kangentic_agent_codex::codex::config_toml::CodexConfig;
use kangentic_agent_codex::codex::detector::codex_detector;
use kangentic_agent_codex::codex::help_features::*;
use kangentic_agent_codex::codex::hook_manager::*;
use kangentic_agent_codex::codex::hook_trust::trust_entries_of;
use kangentic_agent_codex::codex::model_catalog::CodexModelCatalog;
use kangentic_agent_codex::launch::SpawnCommandOptions;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::agent::hooks::hook_utils::AgentHook;
use kangentic_shared_types::SessionIdHookLoadPhase;
use serde_json::{Value, json};

use crate::fake_disk::FakeDisk;
use crate::outside::{
    HANGS, Host, detection_of, detection_with, failed, host_gone, host_printed, logged,
    pretend_programs, printed,
};
use crate::{Computer, each_case, target_named};

const HELP: &str =
    include_str!("../../../../../../../tests/fixtures/codex-help/codex-0.171.0-help.txt");
const EXEC_HELP: &str =
    include_str!("../../../../../../../tests/fixtures/codex-help/codex-0.171.0-exec-help.txt");

/// The hook's program is one word here, as `node <script>` is in the recordings. Some shells double a backslash.
fn as_hook(text: &str) -> String {
    text.replace(r"\\codex-event-bridge", r"\codex-event-bridge")
        .replace(r".kangentic\codex-event-bridge.exe event-bridge", "HOOK")
        .replace(".kangentic/codex-event-bridge event-bridge", "HOOK")
}

fn hook_set(name: Option<&str>) -> CodexHookSet {
    if name == Some("extended") {
        CodexHookSet::Extended
    } else {
        CodexHookSet::Base
    }
}

/// The target of a launch, in a distro whose network is like this.
fn launch_target(name: &str, networking_mode: &str) -> Option<CliTarget> {
    let target = target_named(name, "codex")?;
    let mut place = target.place().clone();
    if let CliPlace::Wsl(distro) = &mut place {
        distro.facts.networking_mode = serde_json::from_value(json!(networking_mode)).unwrap();
    }
    Some(CliTarget::new(place, target.linux_cli_path()))
}

#[test]
fn builds_the_command() {
    for (fixture, platform, program) in [
        ("codex-command-linux", Platform::Linux, "/app/hook"),
        ("codex-command-win32", Platform::Windows, "C:/app/hook.exe"),
    ] {
        each_case(fixture, |case| {
            let mut recorded: Value = case.argument(0);
            let findings = CodexFindings {
                hook_state_override: recorded["codexHookStateOverride"]
                    .as_str()
                    .map(str::to_owned),
                hook_set: hook_set(recorded["codexHookSet"].as_str()),
                help_features: recorded["codexHelpFeatures"].as_object().map(|features| {
                    CodexHelpFeatures {
                        model_override: features["modelOverride"] == true,
                        approve_for_me: features["approveForMe"] == true,
                        exec_approve_for_me: features["execApproveForMe"] == true,
                    }
                }),
            };
            recorded["agentPath"] = recorded["codexPath"].take();
            let mut options: SpawnCommandOptions = serde_json::from_value(recorded).unwrap();
            let (place, networking_mode): (String, String) = (case.argument(1), case.argument(2));
            options.cli_target = launch_target(&place, &networking_mode);

            let computer = Computer::with(FakeDisk::of(case), platform);
            computer.disk.put(program, "the hook program");
            let hook = AgentHook::new(program, platform);
            let built = build_codex_command(&computer.machine, &hook, &options, &findings);
            case.assert_returns(&json!({
                "command": as_hook(&built.command),
                "hooksPassed": built.hooks_passed,
                "env": build_codex_env(&options),
            }));
            computer.disk.remove(program);
            for (path, text) in computer.disk.files() {
                if path.ends_with("hook.sh") {
                    computer
                        .disk
                        .put(&path, format!("a script of {} bytes", text.len()));
                }
            }
            case.assert_files(&computer.disk.files());
        });
    }
    each_case("codex-effort-args", |case| {
        let effort: Option<String> = case.argument(0);
        case.assert_returns(&codex_effort_exec_args(effort.as_deref()));
    });
}

/// A launch that gets every hook.
fn hooked_launch(
    findings: &CodexFindings,
    computer: &Computer,
    program: &str,
    target: Option<CliTarget>,
) -> (CodexCommand, Vec<String>) {
    let mut options: SpawnCommandOptions = serde_json::from_value(json!({
        "agentPath": "codex", "taskId": "task-1", "cwd": "/home/dev/project", "permissionMode": "default",
        "eventsOutputPath": "/home/dev/project/session/events.jsonl", "shell": "bash",
        "mcpServerEnabled": true, "mcpServerUrl": "http://127.0.0.1:4000/mcp", "mcpServerToken": "token",
    }))
    .unwrap();
    options.cli_target = target;
    let hook = AgentHook::new(program, Platform::Linux);
    logged(|| build_codex_command(&computer.machine, &hook, &options, findings))
}

fn confirmed() -> CodexFindings {
    let entry = CodexHookTrustEntry {
        key: "k".to_owned(),
        hash: format!("sha256:{}", "a".repeat(64)),
    };
    CodexFindings {
        hook_state_override: codex_hook_state_override(&[entry]),
        hook_set: CodexHookSet::Extended,
        help_features: None,
    }
}

#[test]
fn starts_without_hooks_when_their_program_cannot_be_placed() {
    let no_program = Computer::with(FakeDisk::default(), Platform::Linux);
    let no_folder = Computer::with(FakeDisk::default(), Platform::Linux);
    no_folder.disk.put("/app/hook", "x");
    let refused = std::io::ErrorKind::PermissionDenied;
    no_folder
        .disk
        .fail("write", "/home/dev/project/.kangentic", refused);
    for computer in [no_program, no_folder] {
        let (built, log) = hooked_launch(&confirmed(), &computer, "/app/hook", None);
        assert!(!built.hooks_passed);
        assert!(!built.command.contains("hooks."), "{}", built.command);
        assert!(built.command.contains("check_for_update_on_startup=false"));
        assert!(
            log[0].starts_with("[codex] Could not copy the event bridge into the workspace"),
            "{log:?}"
        );
    }
}

/// In a distro that does not reach this computer's own address.
#[test]
fn starts_in_a_distro_without_what_cannot_be_placed_there() {
    let refused = std::io::ErrorKind::PermissionDenied;
    let no_bridge = "[codex] Could not prepare the WSL MCP bridge";
    let no_hooks = "[codex] Could not prepare the WSL hook script";
    for (path, has_tools, warnings) in [
        (None, true, vec![]),
        (Some("/home/dev/project/.kangentic"), true, vec![no_hooks]),
        (
            Some("/home/dev/project/session/wsl-hooks/wsl-hook.sh"),
            false,
            vec![no_bridge, no_hooks],
        ),
    ] {
        let computer = Computer::with(FakeDisk::default(), Platform::Linux);
        if let Some(path) = path {
            computer.disk.fail("write", path, refused);
        }
        let target = launch_target("wsl", "nat");
        let (built, log) = hooked_launch(&confirmed(), &computer, "/app/hook", target);
        let command = &built.command;
        assert_eq!(
            command.contains("mcp_servers.kangentic"),
            has_tools,
            "{command}"
        );
        assert_eq!(
            built.hooks_passed,
            !warnings.contains(&no_hooks),
            "{command}"
        );
        assert_eq!(command.contains("hooks."), built.hooks_passed, "{command}");
        assert_eq!(log.len(), warnings.len(), "{log:?}");
        for (line, warning) in log.iter().zip(warnings) {
            assert!(line.starts_with(warning), "{line}");
        }
    }
}

#[test]
fn passes_hooks_a_shell_and_toml_carry_as_they_are() {
    for platform in [Platform::Windows, Platform::Linux] {
        for runner in [CodexHookRunner::Program, CodexHookRunner::Wsl] {
            for hook in codex_hook_definitions(platform, runner, CodexHookSet::Extended) {
                assert!(
                    !hook.config_override.contains('"'),
                    "{}",
                    hook.config_override
                );
                let is_plain =
                    |unit: char| unit.is_ascii_alphanumeric() || r"_./:+=-\ ".contains(unit);
                assert!(hook.command.chars().all(is_plain), "{}", hook.command);
            }
        }
        let hook =
            &codex_hook_definitions(platform, CodexHookRunner::Program, CodexHookSet::Base)[0];
        let command = if platform.is_windows() {
            r".kangentic\codex-event-bridge.exe event-bridge env:KANGENTIC_EVENTS_PATH session_start"
        } else {
            ".kangentic/codex-event-bridge event-bridge env:KANGENTIC_EVENTS_PATH session_start"
        };
        assert_eq!(hook.command, command);
    }
    // cmd takes a line of 8191 characters, and a prompt has to fit too.
    let definitions = codex_hook_definitions(
        Platform::Windows,
        CodexHookRunner::Program,
        CodexHookSet::Extended,
    );
    let length: usize = definitions
        .iter()
        .map(|hook| hook.config_override.len() + 6)
        .sum();
    assert!(length < 3_000, "{length}");
}

#[test]
fn registers_the_hooks_of_the_original() {
    each_case("codex-hook-definitions", |case| {
        let (runner, set, approval_wait): (String, String, bool) =
            (case.argument(0), case.argument(1), case.argument(2));
        let runner = if runner == "wsl" {
            CodexHookRunner::Wsl
        } else {
            CodexHookRunner::Program
        };
        let set = hook_set(Some(&set));
        for platform in [Platform::Windows, Platform::Linux] {
            let mut definitions = codex_hook_definitions(platform, runner, set);
            for hook in &mut definitions {
                hook.command = as_hook(&hook.command);
                hook.config_override = as_hook(&hook.config_override);
            }
            let overrides = build_codex_hook_overrides(platform, runner, set, approval_wait);
            let overrides: Vec<String> = overrides.iter().map(|value| as_hook(value)).collect();
            case.assert_returns(&json!({ "definitions": definitions, "overrides": overrides }));
        }
    });
    each_case("codex-hook-state", |case| {
        case.assert_returns(&codex_hook_state_override(
            &case.argument::<Vec<CodexHookTrustEntry>>(0),
        ));
    });
}

#[test]
fn takes_the_trust_codex_lists_for_the_hooks_it_was_given() {
    each_case("codex-hook-trust-entries", |case| {
        let passed: Vec<Value> = case.argument(1);
        let passed: Vec<CodexHookDefinition> = passed
            .iter()
            .map(|hook| CodexHookDefinition {
                command: hook["command"].as_str().unwrap().to_owned(),
                timeout_seconds: u32::try_from(hook["timeoutSeconds"].as_u64().unwrap()).unwrap(),
                config_override: hook["override"].as_str().unwrap().to_owned(),
            })
            .collect();
        case.assert_returns(&trust_entries_of(&case.argument::<Value>(0), &passed));
    });
}

#[test]
fn says_what_the_hooks_left_on_the_disk() {
    each_case("codex-hook-load", |case| {
        let machine = Computer::of(case).machine;
        let (events_path, place): (Option<String>, Option<String>) =
            (case.argument(1), case.argument(2));
        let phase: SessionIdHookLoadPhase = case.argument(3);
        let target = place.map(|place| {
            let target = match place.as_str() {
                "ssh" => json!({ "kind": "ssh", "hostId": "host-1", "home": "/home/dev", "shellName": "bash", "localHome": "", "roots": [], "linuxCliPath": "codex" }),
                _ => json!({ "kind": "wsl", "distro": "Ubuntu", "linuxCliPath": "codex" }),
            };
            serde_json::from_value(target).unwrap()
        });
        let question = CodexHookLoadQuestion {
            cwd: "/home/dev/project",
            events_output_path: events_path.as_deref(),
            cli_target: target.as_ref(),
            phase,
        };
        case.assert_returns(&read_codex_hook_load_evidence(&machine, &question));
    });
}

#[test]
fn takes_old_hooks_out_of_the_folder() {
    each_case("codex-legacy-hooks", |case| {
        let computer = Computer::of(case);
        let hook = AgentHook::new("/app/hook", Platform::Linux);
        remove_legacy_hooks(&computer.machine, &hook, "/home/dev/project");
        case.assert_files(&computer.disk.files());
    });
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
}

#[test]
fn changes_the_trust_in_the_users_config() {
    for (fixture, platform) in [
        ("codex-trust-changes-linux", Platform::Linux),
        ("codex-trust-changes-win32", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::with(FakeDisk::of(case), platform);
            let config = CodexConfig::new(computer.machine.clone());
            let steps: Vec<Vec<String>> = case.argument(1);
            let answers: Vec<Value> = runtime().block_on(async {
                let mut answers = Vec::new();
                for step in &steps {
                    let step: Vec<&str> = step.iter().map(String::as_str).collect();
                    let target =
                        target_named_on(step.get(2).copied().unwrap_or_default(), platform);
                    let place = target.as_ref().map(CliTarget::place);
                    answers.push(match step[..] {
                        ["put", path, text] => {
                            computer.disk.put(path, text);
                            Value::Null
                        }
                        ["sweep"] => json!(config.sweep_removed_folder_trust().await),
                        ["move", old, new] => json!(config.migrate_project_data(old, new).await),
                        ["ensure", folder, _] => {
                            json!(config.ensure_worktree_trust(folder, place).await)
                        }
                        ["remove", folder, _] => {
                            json!(config.remove_worktree_trust(folder, place).await)
                        }
                        _ => unreachable!("{step:?}"),
                    });
                }
                answers
            });
            case.assert_returns(&answers);
            case.assert_files(&computer.disk.files());
        });
    }
}

fn target_named_on(name: &str, platform: Platform) -> Option<CliTarget> {
    crate::target_with(name, "codex", platform, &Default::default())
}

#[test]
fn keeps_every_change_of_tasks_that_start_together() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let config = CodexConfig::new(computer.machine.clone());
    let folders: Vec<String> = (0..12)
        .map(|number| format!("/home/dev/task-{number}"))
        .collect();
    let trusted = folders
        .iter()
        .map(|folder| config.ensure_worktree_trust(folder, None));
    runtime().block_on(futures_util::future::join_all(trusted));
    let written = &computer.disk.files()["/home/dev/.codex/config.toml"];
    for folder in &folders {
        assert!(
            written.contains(&format!("[projects.'{folder}']")),
            "{written}"
        );
    }
}

#[test]
fn starts_the_session_when_the_config_cannot_be_written() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let refused = std::io::ErrorKind::PermissionDenied;
    computer.disk.fail("write", "/home/dev/.codex", refused);
    let config = CodexConfig::new(computer.machine.clone());
    let written = runtime().block_on(config.ensure_worktree_trust("/home/dev/project", None));
    assert_eq!(json!(written), "write_failed");
}

#[test]
fn finds_a_flag_in_the_help() {
    each_case("codex-help-lists-flag", |case| {
        let (text, flag): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(
            &json!({ "flag": help_lists_flag(&text, &flag), "model": help_lists_model_flag(&text) }),
        );
    });
}

const WHOLE_BOUND: Duration = Duration::from_secs(1);
const ALL_FEATURES: CodexHelpFeatures = CodexHelpFeatures {
    model_override: true,
    approve_for_me: true,
    exec_approve_for_me: true,
};

/// On Windows, so that a run is told by its whole line.
fn windows() -> Computer {
    Computer::with(FakeDisk::default(), Platform::Windows)
}

fn features_cache(
    computer: &Computer,
    answer: impl Fn(
        &str,
    ) -> Result<
        kangentic_agent_common::utility_process::off_main_exec::ExecOutput,
        kangentic_agent_common::utility_process::off_main_exec::ExecError,
    > + Send
    + Sync
    + 'static,
) -> (CodexHelpFeaturesCache, crate::outside::Runs) {
    let platform = computer.machine.platform;
    let (off_main, runs) = pretend_programs(platform, answer);
    let targets = Arc::clone(&detection_of(computer, Arc::clone(&off_main)).targets);
    (
        CodexHelpFeaturesCache::new(off_main, targets, platform),
        runs,
    )
}

fn both_helps(line: &str) -> &'static str {
    if line.contains("exec --help") {
        EXEC_HELP
    } else {
        HELP
    }
}

#[tokio::test]
async fn reads_both_helps_once_for_the_files_of_one_program() {
    let (cache, runs) = features_cache(&windows(), |line| printed(both_helps(line)));
    let shim = r"C:\npm dir\codex.cmd";
    assert_eq!(cache.features_for(shim), None);
    let (first, second) = tokio::join!(cache.read(shim), cache.read(shim));
    assert_eq!((first, second), (Some(ALL_FEATURES), Some(ALL_FEATURES)));
    let mut lines = runs.asked(|file, _, _| json!(file));
    lines.sort_by_key(ToString::to_string);
    assert_eq!(
        lines,
        [
            r#""C:\npm dir\codex.cmd" --help"#,
            r#""C:\npm dir\codex.cmd" exec --help"#
        ]
    );
    assert_eq!(
        cache.features_for(r"C:\npm dir\codex.ps1"),
        Some(ALL_FEATURES)
    );
    assert_eq!(cache.features_for(r"C:\other\codex.cmd"), None);
    cache
        .settle(&[shim, r"C:\npm dir\codex"], WHOLE_BOUND)
        .await;
    assert_eq!(runs.count(), 2);

    cache.forget(shim);
    assert_eq!(cache.features_for(shim), None);
    cache.settle(&[shim], WHOLE_BOUND).await;
    assert_eq!(
        (runs.count(), cache.features_for(shim)),
        (4, Some(ALL_FEATURES))
    );
    cache.clear();
    assert_eq!(cache.features_for(shim), None);
}

#[tokio::test]
async fn keeps_no_help_that_could_not_be_read() {
    let (cache, runs) = features_cache(&windows(), |_| failed("timeout"));
    assert_eq!(cache.read("codex.cmd").await, None);
    assert_eq!(cache.read("codex.cmd").await, None);
    assert_eq!(runs.count(), 4);

    let (cache, _) = features_cache(&windows(), |line| {
        if line.contains("exec") {
            failed("untracked")
        } else {
            printed(HELP)
        }
    });
    let without_exec = CodexHelpFeatures {
        exec_approve_for_me: false,
        ..ALL_FEATURES
    };
    assert_eq!(cache.read("codex.cmd").await, Some(without_exec));
}

#[tokio::test(start_paused = true)]
async fn a_help_that_failed_does_not_wait_for_the_other() {
    let (cache, runs) = features_cache(&windows(), |line| {
        failed(if line.contains("exec") {
            HANGS
        } else {
            "untracked"
        })
    });
    let read = tokio::time::timeout(WHOLE_BOUND, cache.read("codex.cmd"));
    assert_eq!(read.await.unwrap(), None);
    assert_eq!(runs.count(), 2);
}

/// A Codex in a distro that cannot be read is never asked as one of this computer.
#[tokio::test]
async fn asks_nothing_of_a_codex_whose_distro_does_not_answer() {
    let path = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\codex";
    let computer = windows();
    let (off_main, runs) = pretend_programs(Platform::Windows, |line| printed(both_helps(line)));
    let targets = Arc::clone(&detection_with(&computer, Arc::clone(&off_main), false).targets);
    let cache = CodexHelpFeaturesCache::new(off_main, Arc::clone(&targets), Platform::Windows);
    assert_eq!(cache.read(path).await, None);
    let no_catalog = |_| async { unreachable!() };
    let no_flag = async { unreachable!() };
    let found =
        discover_codex_capabilities(&computer.machine, &targets, path, no_catalog, no_flag).await;
    let nothing = json!({ "supportsModelOverride": false, "effortLevels": [] });
    assert_eq!(serde_json::to_value(found).unwrap(), nothing);
    assert_eq!(runs.count(), 0);
}

#[tokio::test]
async fn drops_the_help_of_a_program_that_was_replaced() {
    let (cache, _) = features_cache(&windows(), |line| printed(both_helps(line)));
    let old = cache.read("codex.cmd");
    cache.forget("codex.cmd");
    assert_eq!(old.await, Some(ALL_FEATURES));
    assert_eq!(cache.features_for("codex.cmd"), None);
}

#[tokio::test]
async fn reads_the_help_of_each_version_on_a_host() {
    let host = Host::that_answers(|request| match request.args.join(" ").as_str() {
        "--help" => Ok(host_printed(HELP)),
        "exec --help" => Ok(host_printed(EXEC_HELP)),
        other => unreachable!("{other}"),
    });
    let (cache, runs) = features_cache(&windows(), |_| failed("not-started"));
    let place = crate::codex_hook_trust::place_on(&host);
    cache.read_on_host(&place, "codex-cli 1").await;
    cache.read_on_host(&place, "codex-cli 1").await;
    assert_eq!(cache.features_for_host("host-1"), Some(ALL_FEATURES));
    assert_eq!(cache.features_for_host("host-2"), None);
    assert_eq!((host.asked().len(), runs.count()), (2, 0));
    assert!(
        host.asked()
            .iter()
            .all(|asked| asked.file == "codex" && asked.timeout_ms == 15_000)
    );

    // The flags of the old version go, also when the new one does not answer.
    let silent = Host::that_answers(|_| Err(host_gone()));
    let place = crate::codex_hook_trust::place_on(&silent);
    cache.read_on_host(&place, "codex-cli 2").await;
    assert_eq!(cache.features_for_host("host-1"), None);
}

#[tokio::test]
async fn reads_no_help_of_a_host_that_prints_none() {
    let without_exec = CodexHelpFeatures {
        exec_approve_for_me: false,
        ..ALL_FEATURES
    };
    for (failing, expected) in [("--help", None), ("exec --help", Some(without_exec))] {
        let host = Host::that_answers(move |request| {
            let mut result = host_printed(HELP);
            if request.args.join(" ") == failing {
                result.code = Some(1);
            }
            Ok(result)
        });
        let (cache, _) = features_cache(&windows(), |_| failed("not-started"));
        let mut place = crate::codex_hook_trust::place_on(&host);
        cache.read_on_host(&place, "codex-cli 1").await;
        assert_eq!(cache.features_for_host("host-1"), expected, "{failing}");
        // With no connection, the flags of the old version still go.
        place.files = None;
        cache.read_on_host(&place, "codex-cli 2").await;
        assert_eq!(cache.features_for_host("host-1"), None);
    }
}

/// A rollout whose records name these models.
fn rollout(models: &[&str]) -> String {
    let record =
        |model: &&str| json!({ "type": "turn_context", "payload": { "model": model } }).to_string();
    models.iter().map(record).collect::<Vec<_>>().join("\n")
}

async fn discover(
    computer: &Computer,
    catalog: Option<CodexModelCatalog>,
    lists_model: bool,
) -> Value {
    let (off_main, _) = pretend_programs(computer.machine.platform, |_| failed("not-started"));
    let targets = Arc::clone(&detection_of(computer, off_main).targets);
    let read_catalog = |target: Option<CliTarget>| async move {
        assert!(target.is_none());
        catalog.map(Arc::new)
    };
    let flag = std::future::ready(lists_model);
    let found =
        discover_codex_capabilities(&computer.machine, &targets, "codex", read_catalog, flag).await;
    serde_json::to_value(found).unwrap()
}

#[tokio::test]
async fn offers_the_models_codex_lists_and_then_those_of_its_rollouts() {
    let catalog = || CodexModelCatalog {
        models: vec!["z-model".to_owned(), "gpt-b".to_owned()],
        display_names: [("z-model".to_owned(), "Z".to_owned())]
            .into_iter()
            .collect(),
        effort_levels: vec!["low".to_owned(), "high".to_owned()],
        ..CodexModelCatalog::default()
    };
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let sessions = "/home/dev/.codex/sessions";
    computer.disk.put(
        &format!("{sessions}/2025/12/31/rollout-a.jsonl"),
        rollout(&["gpt-c", "gpt-a", ""]),
    );
    computer.disk.put(
        &format!("{sessions}/2026/01/02/rollout-b.jsonl"),
        format!("no json\n{}", rollout(&["gpt-b", "gpt-a"])),
    );
    computer.disk.put(
        &format!("{sessions}/2026/01/02/notes.txt"),
        rollout(&["not-a-rollout"]),
    );
    let with_catalog = json!({
        "supportsModelOverride": true,
        "models": ["z-model", "gpt-b", "gpt-a", "gpt-c"],
        "modelDisplayNames": { "z-model": "Z" },
        "effortLevels": ["low", "high"],
    });
    assert_eq!(
        discover(&computer, Some(catalog()), true).await,
        with_catalog
    );
    let from_rollouts = json!({ "supportsModelOverride": true, "models": ["gpt-a", "gpt-b", "gpt-c"], "effortLevels": [] });
    assert_eq!(discover(&computer, None, true).await, from_rollouts);
    let no_flag = discover(&computer, Some(catalog()), false).await;
    assert_eq!(
        (&no_flag["models"], &no_flag["effortLevels"]),
        (&Value::Null, &json!(["low", "high"]))
    );
    let nothing = Computer::with(FakeDisk::default(), Platform::Linux);
    let nothing = discover(&nothing, None, true).await;
    assert_eq!(
        nothing,
        json!({ "supportsModelOverride": true, "effortLevels": [] })
    );
}

#[tokio::test]
async fn reads_the_version_codex_prints() {
    for (output, version) in [
        ("codex-cli 0.171.0\n", Some("0.171.0")),
        ("0.99.0", Some("0.99.0")),
        ("codex-cli  ", Some("codex-cli")),
    ] {
        let computer = Computer::with(FakeDisk::default(), Platform::Linux);
        computer.disk.put("/opt/codex", "x");
        let (off_main, _) = pretend_programs(Platform::Linux, move |_| printed(output));
        let detector = codex_detector(&computer.machine, detection_of(&computer, off_main));
        let found = detector
            .detect(Some("/opt/codex"), Default::default())
            .await;
        assert_eq!(found.version.as_deref(), version, "{output}");
    }
}

/// A copy of the hook program that cannot be looked at says nothing about the setup.
#[test]
fn knows_nothing_of_hooks_whose_copy_cannot_be_looked_at() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let events = "/home/dev/project/.kangentic/sessions/s/events.jsonl";
    computer
        .disk
        .put_folder("/home/dev/project/.kangentic/sessions/s");
    let copy = format!(
        "/home/dev/project/.kangentic/{}",
        kangentic_agent_codex::codex::hook_manager::codex_hook_copy_name(Platform::Linux)
    );
    computer
        .disk
        .fail("stat", &copy, std::io::ErrorKind::PermissionDenied);
    let question = CodexHookLoadQuestion {
        cwd: "/home/dev/project",
        events_output_path: Some(events),
        cli_target: None,
        phase: SessionIdHookLoadPhase::Window,
    };
    assert_eq!(
        read_codex_hook_load_evidence(&computer.machine, &question),
        kangentic_shared_types::SessionIdHookLoadEvidence::Unknown
    );
}
