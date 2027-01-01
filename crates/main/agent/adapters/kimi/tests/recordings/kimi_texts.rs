//! What Kimi prints and what its files say, from their text alone: `record/kimi-texts.ts`.

use std::cell::Cell;

use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_kimi::ActivityDetection;
use kangentic_agent_kimi::*;
use kangentic_shared_types::PermissionMode;
use serde_json::{Value, json};

use crate::computer::{Computer, LINUX, SetClock, WINDOWS};
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::{assert_constant, each_case, value_argument};

#[test]
fn reads_the_config() {
    each_case("kimi-config", |case| {
        case.assert_returns(&parse_kimi_code_config(&case.argument::<String>(0)));
    });
    each_case("kimi-capabilities", |case| {
        let config = parse_kimi_code_config(&case.argument::<String>(0));
        case.assert_returns(&capabilities_from_config(&config, case.argument(1)));
    });
    each_case("kimi-help-model-flag", |case| {
        case.assert_returns(&help_text_has_model_flag(&case.argument::<String>(0)));
    });
    each_case("kimi-command-model", |case| {
        let adapter = KimiAdapter::new(Computer::of(LINUX, case).services());
        let model = adapter.configured_model_from_command(&case.argument::<String>(0));
        case.assert_returns(&model);
    });
}

#[test]
fn reads_what_the_cli_prints() {
    each_case("kimi-version", |case| {
        case.assert_returns(&parse_kimi_version(&case.argument::<String>(0)));
    });
    each_case("kimi-last-assistant-text", |case| {
        case.assert_returns(&last_assistant_text(&case.argument::<String>(0)));
    });
    each_case("kimi-id-from-output", |case| {
        case.assert_returns(&KimiAdapter::session_id_from_output(
            &case.argument::<String>(0),
        ));
    });
    each_case("kimi-screens", |case| {
        let data: String = case.argument(0);
        let seen = [
            KimiAdapter::detect_idle(&data),
            KimiAdapter::detect_first_output(&data),
        ];
        case.assert_returns(&seen);
    });
}

#[test]
fn reads_the_parts_of_a_record() {
    let nothing = Value::Null;
    each_case("kimi-content-text", |case| {
        let value = value_argument(case, 0);
        case.assert_returns(&content_parts_text(value.as_ref().unwrap_or(&nothing)));
    });
    each_case("kimi-record-time", |case| {
        let value = value_argument(case, 0);
        case.assert_returns(&parse_record_time(
            value.as_ref(),
            &*SetClock::at(RECORDED_AT_MS),
        ));
    });
}

#[test]
fn reads_the_list_of_sessions() {
    each_case("kimi-session-index", |case| {
        case.assert_returns(&parse_kimi_session_index(&case.argument::<String>(0)));
    });
    each_case("kimi-ids-in-folder", |case| {
        let (text, folder): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&kimi_session_ids_in_folder(&text, &folder));
    });
    each_case("kimi-compare-key", |case| {
        case.assert_returns(&kimi_work_dir_compare_key(&case.argument::<String>(0)));
    });
    for (fixture, platform) in [
        ("kimi-wire-path-linux", LINUX),
        ("kimi-wire-path-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            case.assert_returns(&kimi_main_wire_path(&case.argument::<String>(0), platform));
        });
    }
}

/// The lines every agent's cleanup drops are not in the recorded texts, so dropping Kimi's own is all there is.
#[test]
fn takes_the_lines_of_the_cli_out_of_a_terminal() {
    let cleaned = |text: &str| {
        let is_noise = |line: &str, patterns: &[JsRegex]| {
            patterns.iter().any(|pattern| pattern.is_match(line))
        };
        let own = |lines: &[&str], patterns: &[JsRegex]| {
            let kept = lines.iter().filter(|line| !is_noise(line, patterns));
            kept.map(|line| (*line).to_owned()).collect()
        };
        clean_kimi_transcript(text, own, |text| {
            let text = text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        })
    };
    each_case("kimi-cleanup", |case| {
        case.assert_returns(&cleaned(&case.argument::<String>(0)));
    });
    each_case("kimi-noise", |case| {
        let line: String = case.argument(0);
        let is_dropped = Cell::new(false);
        clean_kimi_transcript(
            &line,
            |lines, patterns| {
                is_dropped.set(patterns.iter().any(|pattern| pattern.is_match(lines[0])));
                Vec::new()
            },
            |_| None,
        );
        case.assert_returns(&is_dropped.get());
    });
}

#[test]
fn says_what_kimi_can_do() {
    each_case("kimi-permission-flags", |case| {
        case.assert_returns(&kimi_permission_flags(case.argument::<PermissionMode>(0)));
    });
    let tools = KimiAdapter::file_change_tools();
    let tools = tools
        .iter()
        .map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }));
    let remote_files = KimiAdapter::REMOTE_FILES;
    assert!(remote_files.private.is_empty());
    let delivery = if KimiAdapter::TYPES_PROMPTS {
        "typed"
    } else {
        "argument"
    };
    let activity = match KimiAdapter::ACTIVITY {
        ActivityDetection::Hooks => "hooks",
        ActivityDetection::HooksAndPty => "hooks_and_pty",
        ActivityDetection::Pty => "pty",
    };
    assert_constant(
        "kimi-facts",
        &json!({
            "name": KimiAdapter::NAME,
            "displayName": KimiAdapter::DISPLAY_NAME,
            "reportsCompaction": KimiAdapter::REPORTS_COMPACTION,
            "sessionType": KimiAdapter::SESSION_TYPE,
            "processNames": KimiAdapter::PROCESS_NAMES,
            "supportsCallerSessionId": KimiAdapter::SUPPORTS_CALLER_SESSION_ID,
            "capturesInteractiveSessionId": KimiAdapter::CAPTURES_INTERACTIVE_SESSION_ID,
            "promptDelivery": [delivery, delivery],
            "supportsWslCli": KimiAdapter::SUPPORTS_WSL_CLI,
            "remoteCliName": KimiAdapter::REMOTE_CLI_NAME,
            "remoteFiles": { "home": remote_files.home, "project": remote_files.project },
            "permissions": KimiAdapter::permissions(),
            "defaultPermission": KimiAdapter::DEFAULT_PERMISSION,
            "scopesTranscriptReadsByTime": KimiAdapter::SCOPES_TRANSCRIPT_READS_BY_TIME,
            "subagentSpawnToolName": KimiAdapter::SUBAGENT_SPAWN_TOOL_NAME,
            "fileChangeTools": tools.collect::<Vec<_>>(),
            "exitSequence": KimiAdapter::exit_sequence(),
            "reportsTurnEnd": KimiAdapter::REPORTS_TURN_END,
            "activity": activity,
            "startsAtFirstPrompt": KimiAdapter::CONVERSATION_STARTS_AT_FIRST_PROMPT,
            "isFullRewrite": KimiAdapter::SESSION_HISTORY_IS_FULL_REWRITE,
            "subagentTool": KIMI_SUBAGENT_TOOL,
            "hookCopy": KIMI_WSL_HOOK_COPY_NAME,
        }),
    );
}

/// The paths the original tries are the ones a CLI is found at when `PATH` has none.
#[test]
fn finds_the_cli_where_its_installer_puts_it() {
    use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;

    use crate::finish;
    use crate::outside::printed;

    for (fixture, platform) in [
        ("kimi-fallback-paths-linux", LINUX),
        ("kimi-fallback-paths-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let detected = |platform: Platform, path: &str| {
                let disk = FakeDisk::of(case);
                disk.put(path, "MZ");
                let computer = Computer::with_programs(platform, disk, |_| printed("2.4.1\n"));
                let adapter = KimiAdapter::new(computer.services());
                let info = finish(adapter.detect(None, DetectOptions::default()));
                (info.found, info.path.clone(), info.version.clone())
            };
            let paths = fallback_paths_of(platform);
            case.assert_returns(&paths);
            for path in &paths {
                let found = (true, Some(path.clone()), Some("2.4.1".to_owned()));
                assert_eq!(detected(platform, path), found);
            }
        });
    }
}

/// As recorded in `kimi-fallback-paths-*`, whose test says where each is looked for.
fn fallback_paths_of(platform: Platform) -> Vec<String> {
    if platform.is_windows() {
        return vec![r"C:\Users\dev\.kimi-code\bin\kimi.exe".to_owned()];
    }
    let folders = [
        "/home/dev/.kimi-code/bin",
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/home/linuxbrew/.linuxbrew/bin",
        "/home/dev/.npm-global/bin",
        "/home/dev/.volta/bin",
        "/home/dev/.bun/bin",
        "/home/dev/.local/bin",
        "/home/dev/.cargo/bin",
        "/home/dev/bin",
        "/home/dev/.nvm/versions/node/v24/bin",
    ];
    folders.map(|folder| format!("{folder}/kimi")).into()
}
