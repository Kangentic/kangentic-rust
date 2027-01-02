use kangentic_shared_domain::activity_engine::*;
use kangentic_shared_domain::agent::*;
use kangentic_shared_types::{
    ActivityState, AgentAccount, AgentCapabilities, AppConfigAgent, ModelAliasOption, Number,
    RateLimitWindow,
};
use serde_json::{Value, json};

use crate::{assert_constant, each_case, text};

#[test]
fn sorts_activity_into_two_buckets() {
    each_case("activity-disposition", |case| {
        let state: Option<ActivityState> = case.argument(0);
        case.assert_returns(&(
            state.map(disposition_of),
            requires_user_interaction(state),
            is_active(state),
        ));
    });
    assert_constant(
        "activity-constants",
        &[
            NO_ACTIVITY_HOLD_FLAG,
            MARK_BACKGROUND_SERVICE_TOOL,
            SHELL_ID_PATTERN_SOURCE,
        ],
    );
}

#[test]
fn names_accounts_and_windows() {
    each_case("rate-limit-window-key", |case| {
        case.assert_returns(&rate_limit_window_key(
            &case.argument::<String>(0),
            text(case, 1).as_deref(),
        ));
    });
    each_case("is-agent-account-kind", |case| {
        case.assert_returns(&agent_account_kind(&case.argument(0)).is_some());
    });
    each_case("is-signed-out-status", |case| {
        case.assert_returns(&is_signed_out_status(case.argument(0)));
    });
    each_case("account-name-and-hidden", |case| {
        let account: AgentAccount = case.argument(0);
        case.assert_returns(&(account_display_name(&account), is_hidden_account(&account)));
    });
}

#[test]
fn knows_when_an_account_can_work_again() {
    each_case("is-live-rate-limit-window", |case| {
        case.assert_returns(&is_live_rate_limit_window(
            &case.argument(0),
            case.argument(1),
        ));
    });
    each_case("account-frees-at", |case| {
        case.assert_returns(&account_frees_at(
            &case.argument::<Vec<RateLimitWindow>>(0),
            case.argument(1),
        ));
    });
}

#[test]
fn caps_sessions() {
    each_case("agent-session-cap", |case| {
        let agent: Option<AppConfigAgent> = case.argument(0);
        case.assert_returns(&agent_session_cap(agent.as_ref()));
    });
}

#[test]
fn reads_background_commands() {
    each_case("shell-id-pattern", |case| {
        case.assert_returns(&is_shell_id(&case.argument::<String>(0)));
    });
    each_case("newer/named-shell-id", |case| {
        case.assert_returns(&named_shell_id_of(&case.argument(0)));
    });
    each_case("background-command-spec", |case| {
        let spec: BackgroundCommandSpec = case.argument(0);
        case.assert_returns(&serde_json::to_string(&spec).unwrap());
    });
    let support = json!({ "source": "session-history", "launchHint": false });
    let read: BackgroundCommandSupport = serde_json::from_value(support.clone()).unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), support);
}

#[test]
fn keeps_the_shape_of_a_listed_agent() {
    let listed = r#"{"agent":"claude","unsupportedTarget":true}"#;
    let read: ListedAgent = serde_json::from_str(listed).unwrap();
    assert_eq!(serde_json::to_string(&read).unwrap(), listed);
}

#[test]
fn offers_effort_levels() {
    each_case("effort-levels-for-model", |case| {
        let capabilities: Option<AgentCapabilities> = case.argument(0);
        case.assert_returns(&effort_levels_for_model(
            capabilities.as_ref(),
            text(case, 1).as_deref(),
        ));
    });
    each_case("session-effort-levels", |case| {
        let capabilities: Option<AgentCapabilities> = case.argument(0);
        case.assert_returns(&session_effort_levels(
            capabilities.as_ref(),
            text(case, 1).as_deref(),
        ));
    });
}

#[test]
fn reads_and_names_model_ids() {
    each_case("parse-model-id", |case| {
        case.assert_returns(&parse_model_id(&case.argument::<String>(0)));
    });
    each_case("humanize-model-id", |case| {
        case.assert_returns(&humanize_model_id(&case.argument::<String>(0)));
    });
    each_case("base-model-label", |case| {
        case.assert_returns(&base_model_label(
            text(case, 0).as_deref(),
            &case.argument::<String>(1),
        ));
    });
    each_case("resolve-model-selector", |case| {
        let input: String = case.argument(0);
        case.assert_returns(&(
            resolve_model_selector(&input),
            resolve_spaced_model_name(&input),
            has_model_id_shape(&input),
            resolve_effort_selector(&input),
        ));
    });
}

#[test]
fn compares_model_versions() {
    each_case("parse-model-family", |case| {
        case.assert_returns(&parse_model_family(&case.argument::<String>(0)));
    });
    each_case("compare-model-version", |case| {
        let order = compare_model_version(
            &case.argument::<Vec<Number>>(0),
            &case.argument::<Vec<Number>>(1),
        );
        case.assert_returns(&(order as i8));
    });
}

#[test]
fn groups_models_for_the_picker() {
    each_case("group-model-ids", |case| {
        case.assert_returns(&group_model_ids(&case.argument::<Vec<String>>(0)));
    });
    each_case("plan-model-picker-rows", |case| {
        let aliases: Option<Vec<ModelAliasOption>> = case.argument(1);
        let rows = plan_model_picker_rows(
            &case.argument::<Vec<String>>(0),
            &aliases.unwrap_or_default(),
        );
        case.assert_returns(&rows);
        let written: Value = serde_json::to_value(&rows).unwrap();
        assert_eq!(
            serde_json::from_value::<ModelPickerRows>(written).unwrap(),
            rows
        );
    });
    each_case("newer-model-for", |case| {
        case.assert_returns(&newer_model_for(
            &case.argument::<String>(0),
            &case.argument::<Vec<String>>(1),
        ));
    });
}
