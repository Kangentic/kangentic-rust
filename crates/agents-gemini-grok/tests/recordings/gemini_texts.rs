//! What Gemini prints and what its files say, from their text alone: `record/gemini-texts.ts`.

use std::sync::LazyLock;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hook_utils::AgentHook;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::accounts::{HardlinkHolds, SharedEntry, SharedHow};
use kangentic_agents_gemini_grok::gemini::*;
use kangentic_agents_gemini_grok::{ActivityDetection, HandoffText, Machine, SettingsChangeSpec};
use kangentic_port_fixtures::Case;
use serde_json::{Map, Value, json};

use crate::computer::{Computer, HOOK_PROGRAM, LINUX, WINDOWS, place_of, stored_place_of};
use crate::fake_disk::FakeDisk;
use crate::inputs::without_programs;
use crate::outside::logged;
use crate::{assert_constant, each_case, finish, value_argument};

/// Stands in for the cleanup another crate has. No recorded text has a line or a paragraph that one drops.
struct Cleanup;

impl HandoffText for Cleanup {
    fn filter_noise_lines<'text>(
        &self,
        lines: Vec<&'text str>,
        agent_patterns: &[JsRegex],
    ) -> Vec<&'text str> {
        let is_noise = |line: &str| agent_patterns.iter().any(|pattern| pattern.is_match(line));
        lines.into_iter().filter(|line| !is_noise(line)).collect()
    }

    fn finalize_transcript(&self, text: &str) -> Option<String> {
        static EMPTY_LINES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("\n{3,}", "g"));
        let text = EMPTY_LINES.replace_all(text, "\n\n");
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// The computer of a case whose first argument is a variable, or `null`.
fn machine_with(platform: Platform, name: &str, case: &Case) -> Machine {
    let computer = Computer::new(platform, FakeDisk::default());
    match case.argument::<Option<String>>(0) {
        Some(value) => computer.with_variable(name, &value).machine,
        None => computer.machine,
    }
}

fn plain_machine(platform: Platform) -> Machine {
    Computer::new(platform, FakeDisk::default()).machine
}

#[test]
fn reads_what_the_cli_prints() {
    each_case("gemini-answer-events", |case| {
        let text: String = case.argument(0);
        case.assert_returns(&text.split('\n').map(gemini_answer_events).collect::<Vec<_>>());
    });
    each_case("gemini-answer", |case| {
        case.assert_result(&extract_gemini_answer(&case.argument::<String>(0)));
    });
    each_case("gemini-idle", |case| {
        let data: String = case.argument(0);
        case.assert_returns(&[
            GeminiAdapter::detect_idle(&data),
            GeminiAdapter::detect_first_output(&data),
        ]);
    });
    each_case("gemini-event-line", |case| {
        case.assert_returns(&GeminiAdapter::parse_event(&case.argument::<String>(0)));
    });
    each_case("gemini-cleanup", |case| {
        case.assert_returns(&clean_gemini_transcript(&case.argument::<String>(0), &Cleanup));
    });
    for (fixture, platform) in [
        ("gemini-setup-failure-linux", LINUX),
        ("gemini-setup-failure-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let [output, settings]: [String; 2] = [0, 1].map(|index| case.argument(index));
            let adapter = GeminiAdapter::new(Computer::new(platform, FakeDisk::default()).services());
            case.assert_returns(&[
                adapter.identify_user_setup_failure(&output),
                identify_rejected_home_settings(&output, &settings, platform),
            ]);
        });
    }
}

#[test]
fn names_a_model() {
    each_case("gemini-command-model", |case| {
        let command: String = case.argument(0);
        let configured = GeminiAdapter::configured_model_from_command(&command);
        case.assert_returns(&(model_from_gemini_command(&command), configured));
    });
    each_case("gemini-model-name", |case| {
        let id: String = case.argument(0);
        let shown = GeminiAdapter::model_display_name(&id);
        case.assert_returns(&(gemini_model_display_name(&id), shown));
    });
    each_case("gemini-injection", |case| {
        let [model, effort]: [Option<String>; 2] = [1, 3].map(|index| case.argument(index));
        let change = SettingsChangeSpec {
            model_changed: case.argument(0),
            model: model.as_deref(),
            effort_changed: case.argument::<Option<bool>>(2).unwrap_or(false),
            effort: effort.as_deref(),
        };
        case.assert_returns(&GeminiAdapter::injection_sequence(change));
    });
}

#[test]
fn finds_the_session_in_a_text() {
    each_case("gemini-hook-session", |case| {
        let context: String = case.argument(0);
        let (id, lines) = logged(|| GeminiAdapter::session_id_from_hook(&context));
        case.assert_returns(&json!({ "result": id, "lines": lines }));
    });
    each_case("gemini-output-session", |case| {
        case.assert_returns(&GeminiAdapter::session_id_from_output(
            &case.argument::<String>(0),
        ));
    });
}

#[test]
fn reads_the_use_of_a_chat() {
    each_case("gemini-history", |case| {
        case.assert_returns(&parse_gemini_session_history(&case.argument::<String>(0)));
    });
    each_case("gemini-result-tokens", |case| {
        let result = value_argument(case, 0).unwrap_or_default();
        let tokens = estimate_result_tokens(&result).map(kangentic_shared_types::Number::new);
        case.assert_returns(&tokens);
    });
    each_case("gemini-turn-usage", |case| {
        case.assert_returns(&turn_usage_from_tokens(value_argument(case, 0).as_ref()));
    });
}

#[test]
fn finds_the_folder_of_the_cli() {
    for (fixture, platform) in [
        ("gemini-home-linux", LINUX),
        ("gemini-home-mac", Platform::MacOs),
        ("gemini-home-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let machine = machine_with(platform, "GEMINI_CLI_HOME", case);
            let (place, cwd) = (place_of(case, 1), case.argument::<String>(2));
            case.assert_returns(&[
                gemini_home_directory(&machine, place.as_ref()),
                gemini_project_directory_name(&cwd, platform),
                gemini_chats_directory(&machine, &cwd, place.as_ref()),
            ]);
        });
    }
}

#[test]
fn knows_the_file_of_a_session_by_its_name() {
    each_case("gemini-chat-name", |case| {
        let (machine, id) = (plain_machine(LINUX), case.argument::<String>(0));
        let paths: Vec<String> = case.argument(1);
        let found = paths
            .iter()
            .map(|path| reported_gemini_chat_file(&machine, &id, Some(path), None));
        case.assert_returns(&found.collect::<Vec<_>>());
    });
    for (fixture, platform) in [
        ("gemini-reported-linux", LINUX),
        ("gemini-reported-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let (machine, place) = (plain_machine(platform), place_of(case, 0));
            let (id, paths): (String, Vec<Option<String>>) = (case.argument(1), case.argument(2));
            let found = paths
                .iter()
                .map(|path| reported_gemini_chat_file(&machine, &id, path.as_deref(), place.as_ref()));
            case.assert_returns(&found.collect::<Vec<_>>());
        });
    }
    each_case("gemini-host-search", |case| {
        let computer = Computer::new(WINDOWS, FakeDisk::default());
        let [id, cwd]: [String; 2] = [0, 1].map(|index| case.argument(index));
        let search = gemini_host_chat_search(&computer.machine, &id, &cwd, &place_of(case, 2).unwrap());
        let adapter = GeminiAdapter::new(computer.services());
        let files = adapter.remote_transcript_files(&id, &cwd, &stored_place_of(case, 2).unwrap());
        case.assert_returns(&(search, files));
    });
}

fn shared_entry_json(entry: &SharedEntry) -> Value {
    let mut shown = json!({ "name": entry.name });
    let more = match &entry.how {
        SharedHow::LinkDir {
            conversation_bearing,
            only_on,
        } => {
            let mut link = json!({ "how": "link-dir", "conversationBearing": conversation_bearing });
            if let Some(platforms) = only_on {
                assert_eq!(platforms, &[Platform::MacOs]);
                link["onlyOn"] = json!(["darwin"]);
            }
            link
        }
        SharedHow::HardlinkFile { holds } => {
            assert_eq!(*holds, HardlinkHolds::Other);
            json!({ "how": "hardlink-file", "conversationBearing": false, "holds": "other" })
        }
        SharedHow::CopyFile(copy) => {
            assert!(copy.transform.is_none() && !copy.report_replaced);
            let mut shown = json!({ "how": "copy-file" });
            if copy.required {
                shown["required"] = json!(true);
            }
            shown
        }
        SharedHow::DeriveJson(derived) => {
            assert!(derived.parse.is_some() && derived.required);
            json!({ "how": "derive-json", "required": true })
        }
        SharedHow::Text(_) | SharedHow::OwnDir => unreachable!("{}", entry.name),
    };
    let more = more.as_object().unwrap().clone();
    shown.as_object_mut().unwrap().extend(more);
    shown
}

#[test]
fn shares_the_users_home_with_an_account() {
    each_case("gemini-settings-text", |case| {
        case.assert_returns(&parse_gemini_settings(&case.argument::<String>(0)));
    });
    each_case("gemini-account-settings", |case| {
        let [source, current]: [Map<String, Value>; 2] = [0, 1].map(|index| case.argument(index));
        case.assert_returns(&derive_gemini_account_settings(&source, &current));
    });
    each_case("gemini-identity", |case| {
        let computer = Computer::of(LINUX, case);
        let identity = identify_gemini_home(&computer.machine, "/h", case.argument(0));
        assert_eq!(identity.org_id, None);
        case.assert_returns(&json!({
            "signedIn": identity.signed_in,
            "email": identity.email,
            "plan": identity.plan,
            "hasSubscription": identity.has_subscription,
        }));
    });
    for (fixture, platform) in [
        ("gemini-account-facts-linux", LINUX),
        ("gemini-account-facts-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let machine = machine_with(platform, "GEMINI_CLI_TRUSTED_FOLDERS_PATH", case);
            let support = gemini_account_support(&machine);
            let entries = support.shared_entries.iter().map(shared_entry_json);
            case.assert_returns(&json!({
                "kind": "folder",
                "defaultHome": (support.default_home)(),
                "accountDataSubfolder": support.account_data_subfolder,
                "accountEnv": (support.account_env)("/accounts/2", "/home/dev/.gemini"),
                "homeEnvVars": support.home_env_vars,
                "loginArgs": support.login_args,
                "loginIsInteractive": support.login_is_interactive,
                "unproven": support.unproven,
                "overridingCredentialEnvVars": support.base.overriding_credential_env_vars,
                "sharedEntries": entries.collect::<Vec<_>>(),
            }));
        });
    }
}

#[test]
fn merges_the_hooks_of_the_user() {
    let ours = AgentHook::new(HOOK_PROGRAM, LINUX);
    each_case("gemini-hooks-build", |case| {
        let (existing, hint): (Value, Option<String>) = (case.argument(0), case.argument(1));
        let call = GeminiHookCall::Program(&ours);
        let shown = match build_gemini_hooks(&ours, &call, &existing, hint.as_deref()) {
            Ok(hooks) => {
                let text = without_programs(&json!(hooks).to_string(), LINUX);
                json!({ "result": serde_json::from_str::<Value>(&text).unwrap() })
            }
            Err(GeminiHooksError::Malformed) => json!({ "refused": true }),
            Err(error) => panic!("{error}"),
        };
        case.assert_returns(&shown);
    });
    each_case("gemini-hooks-strip", |case| {
        let mut settings: Map<String, Value> = case.argument(0);
        let shown = match strip_kangentic_entries(&ours, &mut settings) {
            Ok(changed) => json!({ "result": [changed, settings] }),
            Err(_) => json!({ "refused": true }),
        };
        case.assert_returns(&shown);
    });
}

#[test]
fn says_what_gemini_can_do() {
    let remote_files = GeminiAdapter::REMOTE_FILES;
    assert!(remote_files.private.is_empty());
    assert_eq!(GeminiAdapter::ACTIVITY, ActivityDetection::HooksAndPty);
    let tools = GeminiAdapter::file_change_tools().into_iter();
    let tools = tools.map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }));
    let no_verifier: [Option<()>; 2] = [None, None];
    assert_constant(
        "gemini-facts",
        &json!({
            "name": GeminiAdapter::NAME,
            "displayName": GeminiAdapter::DISPLAY_NAME,
            "reportsCompaction": GeminiAdapter::REPORTS_COMPACTION,
            "sessionType": GeminiAdapter::SESSION_TYPE,
            "processNames": GeminiAdapter::PROCESS_NAMES,
            "supportsCallerSessionId": GeminiAdapter::SUPPORTS_CALLER_SESSION_ID,
            "resumePromptDelivery": if GeminiAdapter::TYPES_RESUME_PROMPT { "typed" } else { "command-line" },
            "kangenticMcp": if GeminiAdapter::HAS_MCP_PER_SESSION { "per-session" } else { "none" },
            "backgroundCommands": GeminiAdapter::BACKGROUND_COMMANDS,
            "supportsWslCli": GeminiAdapter::SUPPORTS_WSL_CLI,
            "remoteCliName": GeminiAdapter::REMOTE_CLI_NAME,
            "permissions": GeminiAdapter::permissions(),
            "defaultPermission": GeminiAdapter::DEFAULT_PERMISSION,
            "pastedImageNativeExtensions": GeminiAdapter::PASTED_IMAGE_NATIVE_EXTENSIONS,
            "supportsReadableDirectories": GeminiAdapter::SUPPORTS_READABLE_DIRECTORIES,
            "scopesTranscriptReadsByTime": GeminiAdapter::SCOPES_TRANSCRIPT_READS_BY_TIME,
            "fileChangeTools": tools.collect::<Vec<_>>(),
            "answerCapabilities": GeminiAdapter::answer_capabilities(),
            "remoteFiles": { "home": remote_files.home, "project": remote_files.project },
            "statusIsFullRewrite": GeminiAdapter::STATUS_FILE_IS_FULL_REWRITE,
            "historyIsFullRewrite": GeminiAdapter::SESSION_HISTORY_IS_FULL_REWRITE,
            "reportsTurnEnd": GeminiAdapter::REPORTS_TURN_END,
            "activity": "hooks_and_pty",
            "status": null,
            "verifiers": no_verifier,
            "exitSequence": GeminiAdapter::EXIT_SEQUENCE,
            "hookShell": "sh-or-powershell",
            "backgroundCommandSpec": gemini_background_command_spec(),
        }),
    );
}

/// `detect returns found: true with override path` of the original's `gemini-adapter.test.ts`, and the paths it
/// looks in when `PATH` has no Gemini.
#[test]
fn finds_the_cli() {
    use kangentic_agent_common::agent::agent_detector::DetectOptions;

    for (path, given) in [
        ("/opt/gemini", Some("/opt/gemini")),
        ("/usr/local/bin/gemini", None),
        ("/home/dev/.local/bin/gemini", None),
    ] {
        let disk = FakeDisk::default();
        disk.put(path, "#!");
        let computer = Computer::with_programs(LINUX, disk, |_| crate::outside::printed("0.66.0\n"));
        let adapter = GeminiAdapter::new(computer.services());
        let info = finish(adapter.detect(given, DetectOptions::default()));
        let found = (info.found, info.path.as_deref(), info.version.as_deref());
        assert_eq!(found, (true, Some(path), Some("0.66.0")));
    }
}
