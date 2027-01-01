use std::collections::HashSet;

use indexmap::IndexMap;
use kangentic_agent_claude::claude::model_display_name::*;
use kangentic_agent_claude::claude::status_parser::*;
use kangentic_agent_claude::claude::transcript::file_change_tools::claude_file_change_tools;
use kangentic_agent_claude::claude::transcript::pasted_content::unwrap_pasted_content;
use kangentic_agent_claude::claude::transcript::thinking_signature::*;
use kangentic_agent_claude::claude::transcript::tool_result_tokens::*;
use kangentic_shared_types::ModelAliasOption;
use serde_json::{Value, json};

use crate::{assert_constant, each_case};

#[test]
fn takes_the_tags_off_a_paste() {
    each_case("unwrap-pasted-content", |case| {
        case.assert_returns(&unwrap_pasted_content(&case.argument::<String>(0)));
    });
}

#[test]
fn reads_the_kind_of_a_thinking_block() {
    each_case("thinking-signature-kind", |case| {
        let signature: String = case.argument(0);
        let kind = decode_thinking_signature_kind(&signature);
        let is_narration = is_narration_signature(Some(&signature.into()));
        case.assert_returns(&(kind, is_narration));
    });
    each_case("is-narration-signature", |case| {
        let signature: Option<Value> = case.argument(0);
        case.assert_returns(&is_narration_signature(signature.as_ref()));
    });
}

#[test]
fn sizes_the_result_of_a_tool() {
    each_case("image-dimensions", |case| {
        case.assert_returns(&read_image_dimensions(&case.argument::<String>(0)));
    });
    each_case("image-tokens", |case| {
        let source: Option<Value> = case.argument(0);
        case.assert_returns(&estimate_image_tokens(source.as_ref()));
    });
    each_case("tool-result-tokens", |case| {
        let content: Option<Value> = case.argument(0);
        case.assert_returns(&estimate_tool_result_tokens(content.as_ref()));
    });
}

#[test]
fn names_a_model() {
    each_case("model-of-command", |case| {
        let command: String = case.argument(0);
        case.assert_returns(&(
            parse_model_from_claude_command(&command),
            configured_model_from_claude_command(&command),
        ));
    });
    each_case("model-id", |case| {
        let id: String = case.argument(0);
        case.assert_returns(&(
            humanize_claude_model_id(&id),
            claude_core_of(&id),
            is_claude_model_id(&id),
            claude_alias_word(&id),
        ));
    });
    each_case("model-display-names", |case| {
        let models: Vec<String> = case.argument(0);
        let cli_names: Option<IndexMap<String, String>> = case.argument(1);
        case.assert_returns(&build_model_display_names(
            models.iter().map(String::as_str),
            &cli_names.unwrap_or_default(),
        ));
    });
    each_case("model-capability-fields", |case| {
        let aliases: Vec<ModelAliasOption> = case.argument(1);
        let cli_names: Option<IndexMap<String, String>> = case.argument(2);
        case.assert_returns(&build_model_capability_fields(
            case.argument(0),
            aliases,
            &cli_names.unwrap_or_default(),
        ));
    });
    each_case("model-argument", |case| {
        let known: HashSet<String> = case.argument(1);
        case.assert_returns(&to_claude_model_argument(
            &case.argument::<String>(0),
            &known,
        ));
    });
}

#[test]
fn names_the_tools_that_change_a_file() {
    let tools = claude_file_change_tools();
    let tools = tools
        .iter()
        .map(|tool| json!({ "tool": tool.tool, "pathField": tool.path_field }));
    assert_constant("file-change-tools", &tools.collect::<Vec<_>>());
}

#[test]
fn reads_the_status_line() {
    let windows = RATE_LIMIT_WINDOWS.map(|window| {
        json!({
            "key": window.key,
            "id": window.id,
            "label": window.label,
            "iconKind": window.icon_kind,
            "windowDurationSeconds": window.window_duration_seconds,
        })
    });
    assert_constant("rate-limit-windows", &windows);
    each_case("parse-status", |case| {
        let raw: String = case.argument(0);
        let status = parse_status_with_meta(&raw);
        assert_eq!(
            parse_status(&raw),
            status.as_ref().map(|status| status.usage.clone())
        );
        case.assert_returns(&status.map(|status| {
            json!({
                "usage": status.usage,
                "meta": { "modelId": status.model_id, "rawUsedPercentage": status.raw_used_percentage },
            })
        }));
    });
}

#[test]
fn reads_what_a_session_start_reports() {
    each_case("parse-session-start", |case| {
        case.assert_returns(&parse_session_start(&case.argument::<String>(0)));
    });
}

/// `Boolean(current_usage)` of the original: a value that is true but no object counts as no tokens, and one that is
/// false as not there.
#[test]
fn estimates_the_tokens_of_a_status_without_a_current_usage() {
    for (current, used) in [
        ("false", 500.0),
        ("0", 500.0),
        ("\"\"", 500.0),
        ("true", 0.0),
        ("1", 0.0),
        ("\"x\"", 0.0),
    ] {
        let raw = format!(
            r#"{{"context_window":{{"context_window_size":1000,"used_percentage":50,"current_usage":{current}}}}}"#
        );
        let usage = parse_status(&raw).unwrap();
        assert_eq!(usage.context_window.used_tokens.get(), used, "{current}");
    }
}

/// An image a tool sends can be in the URL alphabet of base64, and can end in a part of a byte.
#[test]
fn sizes_an_image_in_the_url_alphabet_with_a_character_too_many() {
    let size = read_image_dimensions("iVBORw0KGgoAAAANSUhEUgAA-_8AAD__A").unwrap();
    assert_eq!((size.width, size.height), (64511, 16383));
}
