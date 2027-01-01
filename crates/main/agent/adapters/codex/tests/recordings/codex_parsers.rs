//! What Codex writes about itself, its settings and its models.

use std::sync::Arc;

use kangentic_agent_codex::codex::config_toml::*;
use kangentic_agent_codex::codex::model_catalog::CodexModelCatalog;
use kangentic_agent_codex::codex::model_command::{
    codex_model_command, takes_model_command_arguments,
};
use kangentic_agent_codex::codex::permissions::codex_permissions;
use kangentic_agent_codex::codex::program_status_parser::{
    codex_open_startup_dialog, codex_program_status_parser, codex_records_every_turn,
};
use kangentic_agent_codex::codex::rate_limits::parse_codex_rate_limits;
use kangentic_agent_codex::codex::startup_failure::*;
use kangentic_agent_codex::launch::SettingsChangeSpec;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{Number, StartupScreenFacts};
use serde_json::{Map, Value, json};

use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::{Computer, each_case, target_with};

#[test]
fn reads_the_folders_of_the_config() {
    each_case("codex-config-header", |case| {
        let parsed = parse_header_line(&case.argument::<String>(0));
        let written = parsed.as_ref().map(|header| {
            apply_long_path_prefix(
                strip_long_path_prefix(&header.inner_path),
                header.had_long_path_prefix,
            )
        });
        let parsed = parsed.map(|header| {
            json!({
                "prefix": header.prefix,
                "suffix": header.suffix,
                "quote": header.quote,
                "innerPath": header.inner_path,
                "hadLongPathPrefix": header.had_long_path_prefix,
            })
        });
        case.assert_returns(&json!({ "parsed": parsed, "written": written }));
    });
    for (fixture, platform) in [
        ("codex-config-compare-win32", Platform::Windows),
        ("codex-config-compare-linux", Platform::Linux),
    ] {
        each_case(fixture, |case| {
            let raw: String = case.argument(0);
            let compared = [ConfigPaths::Local(platform), ConfigPaths::Host]
                .map(|paths| normalize_for_compare(&raw, paths));
            case.assert_returns(&compared);
        });
    }
    each_case("codex-trust-level", |case| {
        let lines: Vec<String> = case.argument(0);
        let paths = if case.argument(2) {
            ConfigPaths::Host
        } else {
            ConfigPaths::Local(Platform::Linux)
        };
        let level = read_trust_level(
            lines.iter().map(String::as_str),
            &case.argument::<String>(1),
            paths,
        );
        case.assert_returns(&level);
    });
}

#[test]
fn finds_the_config_of_each_computer() {
    let check = |case: &Case, platform: Platform| {
        let (place, given): (String, Option<String>) = (case.argument(0), case.argument(1));
        let variables: Environment = given
            .into_iter()
            .map(|given| ("CODEX_HOME".to_owned(), given))
            .collect();
        let mut computer = Computer::with(FakeDisk::default(), platform);
        let target = target_with(&place, "codex", platform, &variables);
        computer.machine.environment = Arc::new(move || variables.clone());
        let place = target.as_ref().map(CliTarget::place);
        case.assert_returns(&config_toml_path(&computer.machine, place));
    };
    each_case("codex-config-path-win32", |case| {
        check(case, Platform::Windows)
    });
    each_case("codex-config-path-linux", |case| {
        check(case, Platform::Linux)
    });
}

/// The recordings give a distro and this computer the same folder. Here each has its own.
#[test]
fn a_distro_has_a_codex_home_of_its_own() {
    let set = |folder: &str| -> Environment {
        [("CODEX_HOME".to_owned(), folder.to_owned())]
            .into_iter()
            .collect()
    };
    let mut computer = Computer::with(FakeDisk::default(), Platform::Windows);
    computer.machine.environment = Arc::new(move || set(r"D:\codex-here"));
    let config = |variables: &Environment| {
        let target = target_with("wsl", "codex", Platform::Windows, variables).unwrap();
        config_toml_path(&computer.machine, Some(target.place()))
    };
    assert_eq!(
        config(&set("/home/dev/codex-there")),
        r"\\wsl.localhost\Ubuntu\home\dev\codex-there\config.toml"
    );
    assert_eq!(
        config(&Environment::new()),
        r"\\wsl.localhost\Ubuntu\home\dev\.codex\config.toml"
    );
    assert_eq!(
        config_toml_path(&computer.machine, None),
        r"D:\codex-here\config.toml"
    );
}

#[test]
fn lists_the_permission_modes() {
    each_case("codex-permissions", |case| {
        case.assert_returns(&codex_permissions(case.argument(0)));
    });
}

#[test]
fn reads_how_much_of_the_plan_is_used() {
    each_case("codex-rate-limits", |case| {
        // A missing value is recorded with a tag, and is no object either way.
        let raw = case.raw_argument(0);
        let windows = parse_codex_rate_limits(raw, case.argument::<Number>(1));
        case.assert_returns(&windows);
    });
}

#[test]
fn reads_the_status_codex_writes_to_its_terminal() {
    each_case("codex-program-status", |case| {
        let mut parser = codex_program_status_parser();
        let now = Number::new(RECORDED_AT_MS as f64);
        let chunks: Vec<String> = case.argument(0);
        let events: Vec<_> = chunks
            .iter()
            .map(|chunk| parser.parse_telemetry(chunk, now))
            .collect();
        case.assert_returns(&json!({ "events": events, "facts": parser.status_facts() }));
    });
    each_case("codex-records-every-turn", |case| {
        let version: Option<String> = case.argument(0);
        case.assert_returns(&codex_records_every_turn(version.as_deref()));
    });
}

#[test]
fn says_why_codex_did_not_start() {
    each_case("codex-startup-failure", |case| {
        let text: String = case.argument(0);
        case.assert_returns(&json!({
            "dialog": codex_open_startup_dialog(&text),
            "screen": codex_names_startup_screen(&text),
            "setup": identify_codex_user_setup_failure(&text),
            "missing": codex_names_missing_conversation(&text, "00000000-0000-4000-8000-000000000000"),
            "notice": describe_codex_startup_failure(&text),
        }));
    });
    each_case("codex-startup-screen-waits", |case| {
        let facts = StartupScreenFacts {
            hook_trust: case.argument(1),
        };
        case.assert_returns(&codex_startup_screen_waits_on_user(
            case.argument(0),
            &facts,
        ));
    });
}

/// The catalog a recording was made with.
fn catalog_of(case: &Case, index: usize) -> CodexModelCatalog {
    let recorded: Map<String, Value> = case.argument(index);
    let part = |key: &str| recorded[key].clone();
    CodexModelCatalog {
        models: serde_json::from_value(part("models")).unwrap(),
        display_names: serde_json::from_value(part("displayNames")).unwrap(),
        effort_levels: serde_json::from_value(part("effortLevels")).unwrap(),
        efforts_by_model: serde_json::from_value(part("effortsByModel")).unwrap(),
    }
}

#[test]
fn reads_the_list_of_models() {
    each_case("codex-model-catalog", |case| {
        let pages: Vec<Value> = case.argument(0);
        case.assert_returns(&CodexModelCatalog::of_pages(&pages));
    });
    each_case("codex-accepts-effort", |case| {
        let (effort, model): (String, Option<String>) = (case.argument(1), case.argument(2));
        case.assert_returns(&catalog_of(case, 0).accepts_effort(&effort, model.as_deref()));
    });
}

#[test]
fn types_the_command_that_changes_the_model() {
    each_case("codex-model-command-since", |case| {
        let version: Option<String> = case.argument(0);
        case.assert_returns(&takes_model_command_arguments(version.as_deref()));
    });
    each_case("codex-model-command", |case| {
        let spec: SettingsChangeSpec = case.argument(0);
        case.assert_returns(&codex_model_command(&spec, &catalog_of(case, 1)));
    });
}
