use indexmap::{IndexMap, IndexSet};
use kangentic_agent_launch::terminal::*;
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_types::{AgentStartupScreen, Number, PermissionWaitKind};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{assert_constant, each_case};

/// 2026-12-24T03:00:00.000Z
const NOW: f64 = 1_798_081_200_000.0;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    wait_kinds: IndexMap<String, PermissionWaitKind>,
    settled_states: IndexSet<String>,
    ignores_records_with_id: bool,
    dialog_screens: IndexMap<String, AgentStartupScreen>,
    max_carry: Option<usize>,
}

fn parse(options: Options, texts: &[String]) -> Vec<Value> {
    let mut parser = ProgramStatusParser::new(ProgramStatusParserOptions {
        wait_kinds: options.wait_kinds,
        settled_states: options.settled_states,
        ignores_records_with_id: options.ignores_records_with_id,
        dialog_screens: options.dialog_screens,
        max_carry: options.max_carry,
    });
    let steps = texts.iter().map(|text| {
        let events = parser.parse_telemetry(text, Number::new(NOW));
        json!({ "events": events, "facts": parser.status_facts() })
    });
    steps.collect()
}

#[test]
fn reads_status_records() {
    each_case("program-status-records", |case| {
        case.assert_returns(&program_status_records(&case.argument::<String>(0)));
    });
    each_case("program-status-parser", |case| {
        case.assert_returns(&parse(case.argument(0), &case.argument::<Vec<String>>(1)));
    });
}

#[test]
fn reads_what_a_real_agent_wrote() {
    each_case("codex-status-rings", |case| {
        let ring: String = case.argument(0);
        let options: Options = serde_json::from_value(json!({
            "waitKinds": { "permission": "approval", "question": "question" },
            "settledStates": ["clear", "idle", "done", "error"],
            "ignoresRecordsWithId": true,
            "dialogScreens": { "startup/hooks": "hooks_review", "startup/trust": "trust_prompt" },
        }))
        .unwrap();
        let last = parse(options, std::slice::from_ref(&ring));
        case.assert_returns(&json!({ "records": program_status_records(&ring), "last": last }));
    });
}

#[test]
fn reads_the_last_lines() {
    assert_constant(
        "terminal-limits",
        &(FINAL_OUTPUT_TAIL_CHARACTERS, FINAL_LINES),
    );
    each_case("final-lines-of", |case| {
        case.assert_returns(&final_lines_of(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    });
    each_case("identify-login-failure", |case| {
        let sentences = [
            Regex::new("(?i)log(?:ged)? in").unwrap(),
            Regex::new("run login$").unwrap(),
        ];
        let found = identify_login_failure(&case.argument::<String>(0), |line| {
            sentences.iter().any(|sentence| sentence.is_match(line))
        });
        let as_json =
            |UserSetupMatch { failure, line }| json!({ "failure": failure.as_str(), "line": line });
        case.assert_returns(&found.map(as_json));
    });
}

#[test]
fn names_a_first_screen() {
    #[derive(Deserialize)]
    struct Screen {
        screen: AgentStartupScreen,
        words: Vec<String>,
    }
    each_case("named-startup-screen", |case| {
        let screens: Vec<Screen> = case.argument(1);
        let words: Vec<Vec<&str>> = screens
            .iter()
            .map(|screen| screen.words.iter().map(String::as_str).collect())
            .collect();
        let screens: Vec<StartupScreenWords<'_>> = screens
            .iter()
            .zip(&words)
            .map(|(screen, words)| StartupScreenWords {
                screen: screen.screen,
                words,
            })
            .collect();
        case.assert_returns(&named_startup_screen(&case.argument::<String>(0), &screens));
    });
    each_case("screen-ends-with-prompt", |case| {
        let words: Vec<String> = case.argument(1);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        case.assert_returns(&screen_ends_with_prompt(
            &case.argument::<String>(0),
            &words,
        ));
    });
}

#[test]
fn reads_a_status_bar() {
    each_case("tui-status-bar", |case| {
        let mut reader = TuiStatusBarReader::new();
        let texts: Vec<String> = case.argument(0);
        let read: Vec<Option<Value>> = texts
            .iter()
            .map(|text| {
                let status = reader.read(text)?;
                Some(json!({ "percent": Number::new(status.percent), "model": status.model }))
            })
            .collect();
        case.assert_returns(&read);
    });
    each_case("read-tui-model-name", |case| {
        let before: String = case.argument(0);
        let noise: Option<String> = case.argument(2);
        let without_noise = |line: &str| match &noise {
            Some(noise) => Regex::new(noise).unwrap().replace(line, "").into_owned(),
            None => line.to_owned(),
        };
        let scan = format!("{before}· 5%");
        case.assert_returns(&read_tui_model_name(
            &scan,
            before.len(),
            case.argument(1),
            without_noise,
        ));
    });
}
