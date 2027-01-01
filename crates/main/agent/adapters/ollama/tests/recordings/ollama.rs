//! Ollama. The cases with programs are those of `ollama-adapter.test.ts` and `ollama-ssh-remote.test.ts`.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::agent::cli::cli_target::{place_from_stored, target_of_place};
use kangentic_agent_common::utility_process::off_main_exec::{ExecCommand, ExecError, ExecOutput};
use kangentic_agent_ollama::*;
use kangentic_agent_ollama::{SettingsChangeSpec, SpawnCommandOptions};
use kangentic_shared_types::{PermissionMode, StoredCliTarget};
use serde_json::{Map, Value, json};

use crate::bench::{Bench, distro_target, printed, variables};
use crate::load;

const CLI: &str = "/usr/local/bin/ollama";
const HELP: &str =
    "      --think string[=\"true\"]   Enable thinking mode: true/false or high/medium/low\n";
const LIST: &str = "NAME  ID  SIZE  MODIFIED\nqwen3:8b  abc  5 GB  now\n";

fn adapter(bench: &Bench) -> OllamaAdapter {
    let services = &bench.services;
    OllamaAdapter::new(
        Arc::clone(&services.detection),
        Arc::clone(&services.runs),
        "/home/dev",
    )
}

#[test]
fn declares_what_the_original_does() {
    type Adapter = OllamaAdapter;
    let first_output = ["", " "].map(Adapter::detect_first_output);
    for case in load("ollama-facts") {
        case.assert_returns(&json!({
            "name": Adapter::NAME,
            "displayName": Adapter::DISPLAY_NAME,
            "sessionType": Adapter::SESSION_TYPE,
            "supportsCallerSessionId": Adapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": Adapter::RESUME_PROMPT_DELIVERY,
            "permissions": Adapter::permissions(),
            "defaultPermission": Adapter::DEFAULT_PERMISSION,
            "supportsWslCli": Adapter::SUPPORTS_WSL_CLI,
            "remoteCliName": Adapter::REMOTE_CLI_NAME,
            "liveTelemetryUnsupported": Adapter::live_telemetry_unsupported(),
            "reportsTurnEnd": Adapter::REPORTS_TURN_END,
            "activity": Adapter::ACTIVITY,
            "exitSequence": Adapter::EXIT_SEQUENCE,
            "answerCapabilities": Adapter::ANSWER_CAPABILITIES,
            "firstOutput": first_output,
            "thinkFlag": think_flag("high"),
        }));
    }
}

#[test]
fn reads_what_the_cli_prints() {
    for case in load("ollama-versions") {
        case.assert_returns(&OllamaAdapter::parse_version(&case.argument::<String>(0)));
    }
    for case in load("ollama-think-levels") {
        case.assert_returns(&parse_ollama_think_levels(&case.argument::<String>(0)));
    }
    for case in load("ollama-models") {
        case.assert_returns(&parse_ollama_model_list(&case.argument::<String>(0)));
    }
    for case in load("ollama-configured-models") {
        let command: String = case.argument(0);
        case.assert_returns(&OllamaAdapter::configured_model_from_command(&command));
    }
    for case in load("ollama-idle") {
        case.assert_returns(&OllamaAdapter::detect_idle(&case.argument::<String>(0)));
    }
    for case in load("ollama-injections") {
        let spec: SettingsChangeSpec = case.argument(0);
        case.assert_returns(&OllamaAdapter::injection_sequence(&spec));
    }
}

/// A help that names these levels.
fn help_of(levels: &[String]) -> String {
    match levels {
        [] => "Usage: ollama run\n".to_owned(),
        levels => format!("  --think string  true/false/{}\n", levels.join("/")),
    }
}

async fn starts_as_the_original_on(platform: Platform, recording: &str) {
    for case in load(recording) {
        // `launch` of the recorder fills these in.
        let mut given: Map<String, Value> = case.argument(0);
        let stored: Option<StoredCliTarget> = given
            .remove("stored")
            .map(|stored| serde_json::from_value(stored).unwrap());
        given.entry("cwd").or_insert(json!("/projects/my-app"));
        given.entry("permissionMode").or_insert(json!("default"));
        let mut options: SpawnCommandOptions = serde_json::from_value(given.into()).unwrap();
        let place = stored.as_ref().and_then(place_from_stored);
        options.cli_target = place.as_ref().and_then(target_of_place);
        let bench = Bench::new(platform, variables([]));
        let adapter = adapter(&bench);
        if let Some(levels) = case.argument::<Option<Vec<String>>>(1) {
            let answers = [printed(LIST), printed(&help_of(&levels))];
            bench.programs.answers.lock().unwrap().extend(answers);
            let found = adapter.discover_capabilities(&options.agent_path).await;
            assert_eq!(json!(found.effort_levels), json!(levels));
        }
        let command = adapter.build_command(&options);
        case.assert_returns(&(
            &command,
            OllamaAdapter::configured_model_from_command(&command),
        ));
    }
}

#[tokio::test]
async fn starts_on_linux() {
    starts_as_the_original_on(Platform::Linux, "ollama-launch-linux").await;
}

#[tokio::test]
async fn starts_on_windows() {
    starts_as_the_original_on(Platform::Windows, "ollama-launch-win32").await;
}

fn failed() -> Result<ExecOutput, ExecError> {
    Err(ExecError::Other("no".to_owned()))
}

fn asked(bench: &Bench) -> Vec<ExecCommand> {
    let asked = std::mem::take(&mut *bench.programs.asked.lock().unwrap());
    asked.into_iter().map(|request| request.command).collect()
}

#[tokio::test]
async fn asks_for_models_and_levels_apart() {
    let bench = Bench::new(Platform::Linux, variables([]));
    let adapter = adapter(&bench);
    let discover = async |cli, list, help| {
        bench.programs.answers.lock().unwrap().extend([list, help]);
        json!(adapter.discover_capabilities(cli).await)
    };
    let none = json!({ "supportsModelOverride": true, "effortLevels": [] });
    assert_eq!(discover(CLI, failed(), failed()).await, none);
    let file = |args: &[&str]| ExecCommand::File {
        file: CLI.to_owned(),
        args: args.iter().map(|&arg| arg.to_owned()).collect(),
    };
    assert_eq!(asked(&bench), [file(&["list"]), file(&["run", "--help"])]);
    let models = json!(["qwen3:8b"]);
    let levels = json!(["high", "medium", "low"]);
    let whole = json!({ "supportsModelOverride": true, "models": models, "effortLevels": levels });
    assert_eq!(discover(CLI, printed(LIST), printed(HELP)).await, whole);
    let found = discover(CLI, failed(), printed(HELP)).await;
    assert_eq!(
        (found.get("models"), &found["effortLevels"]),
        (None, &levels)
    );
    // So it is for a CLI that named no levels before: with no daemon the list fails, and the help still answers.
    let fresh = discover("/fresh/ollama", failed(), printed(HELP)).await;
    assert_eq!(
        (fresh.get("models"), &fresh["effortLevels"]),
        (None, &levels)
    );
    // A help that cannot be read keeps the levels of an earlier one, and one that names none does not.
    assert_eq!(discover(CLI, printed(LIST), failed()).await, whole);
    // Another CLI has levels of its own.
    assert_eq!(
        discover("/opt/other/ollama", failed(), failed()).await,
        none
    );
    assert_eq!(discover(CLI, printed(""), printed("")).await, none);
    assert_eq!(discover(CLI, failed(), failed()).await, none);
}

#[tokio::test]
async fn asks_through_the_shell_on_windows() {
    let bench = Bench::new(Platform::Windows, variables([]));
    let adapter = adapter(&bench);
    let answers = [printed(LIST), printed(HELP)];
    bench.programs.answers.lock().unwrap().extend(answers);
    adapter
        .discover_capabilities(r"C:\Users\dev\npm\ollama.cmd")
        .await;
    let asked = asked(&bench);
    for (command, args) in asked.iter().zip(["list", "run --help"]) {
        let ExecCommand::Line(line) = command else {
            unreachable!("{command:?}")
        };
        assert!(
            line.contains("ollama.cmd") && line.ends_with(&format!(" {args}")),
            "{line}"
        );
    }
    assert_eq!(asked.len(), 2);
    // The levels count for every file of the same install.
    let command = |effort: &str| {
        adapter.build_command(&SpawnCommandOptions {
            effort: Some(effort.to_owned()),
            shell: Some("bash".to_owned()),
            ..SpawnCommandOptions::new(
                r"C:\Users\dev\npm\OLLAMA.ps1",
                r"C:\work",
                PermissionMode::Default,
            )
        })
    };
    assert!(command("high").contains("--think=high"));
    assert!(!command("xhigh").contains("--think"));
}

#[tokio::test]
async fn asks_the_ollama_of_a_distro() {
    let bench = Bench::new(Platform::Windows, variables([]));
    bench.programs.have_a_distro("");
    let cli = OllamaCli {
        off_main: Arc::clone(&bench.services.detection.off_main),
        targets: Arc::clone(&bench.services.targets),
        platform: Platform::Windows,
    };
    let target = distro_target("/usr/bin/ollama");
    for known in [Some(&target), None] {
        let answers = [printed(LIST), printed(HELP)];
        bench.programs.answers.lock().unwrap().extend(answers);
        let found = cli
            .discover(r"\\wsl.localhost\Ubuntu\usr\bin\ollama", known)
            .await;
        assert_eq!(found.capabilities.models, Some(vec!["qwen3:8b".to_owned()]));
        assert_eq!(found.think_levels.unwrap().len(), 3);
        let asked = asked(&bench);
        assert_eq!(asked.len(), 2);
        for (command, args) in asked.iter().zip(["list", "--help"]) {
            let command = format!("{command:?}");
            assert!(
                command.contains("/usr/bin/ollama") && command.contains(args),
                "{command}"
            );
        }
    }
}

/// The spawn waits for the levels of the CLI it found, once.
#[tokio::test]
async fn reads_the_levels_before_a_start() {
    let bench = Bench::new(Platform::Linux, variables([]));
    bench.disk.put(CLI, "");
    let adapter = adapter(&bench);
    adapter.ensure_trust().await;
    assert!(asked(&bench).is_empty());
    let answers = [
        printed("ollama version is 0.40.14"),
        printed(LIST),
        printed(HELP),
    ];
    bench.programs.answers.lock().unwrap().extend(answers);
    let found = adapter.detect(Some(CLI), DetectOptions::default()).await;
    assert_eq!(found.version.as_deref(), Some("0.40.14"));
    adapter.ensure_trust().await;
    adapter.ensure_trust().await;
    assert_eq!(asked(&bench).len(), 3);
}

#[tokio::test]
async fn answers_with_the_chosen_model() {
    let bench = Bench::new(Platform::Linux, variables([("PATH", "/usr/bin")]));
    let adapter = adapter(&bench);
    for model in [None, Some(" ")] {
        let refused = adapter.answer_from_context("?".to_owned(), CLI, "/work", model, None);
        let refused = refused.await.unwrap_err().to_string();
        assert_eq!(
            refused,
            "choose a model for Ollama in Settings > Knowledge Graph"
        );
    }
    let answer = async |effort| {
        let print = ("Four.\n".to_owned(), 0);
        bench.replays.prints.lock().unwrap().push_back(print);
        let prompt = "2 + 2?".to_owned();
        let answer = adapter.answer_from_context(prompt, CLI, "/work", Some(" qwen3:8b "), effort);
        assert_eq!(answer.await.unwrap(), "Four.");
        let started = bench.replays.started.lock().unwrap().pop().unwrap();
        assert_eq!((&*started.command, &*started.stdin()), (CLI, "2 + 2?"));
        assert_eq!(started.options.cwd.as_deref(), Some("/work"));
        started.args.join(" ")
    };
    assert_eq!(answer(Some("  ")).await, "run qwen3:8b --hidethinking");
    let learn = async |help: &str| {
        let answers = [printed(LIST), printed(help)];
        bench.programs.answers.lock().unwrap().extend(answers);
        adapter.discover_capabilities(CLI).await;
    };
    learn(HELP).await;
    // The level is not held against the ones the CLI takes.
    assert_eq!(
        answer(Some(" xhigh ")).await,
        "run qwen3:8b --hidethinking --think=xhigh"
    );
    learn("").await;
    assert_eq!(answer(None).await, "run qwen3:8b");
}
