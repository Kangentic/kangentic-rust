//! Errors, sizes, titles and what toasts say.

use kangentic_i18n::Message;
use kangentic_port_fixtures::Case;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{SeenByCore, UpdatePhase};
use kangentic_ui_hooks::commit_graph_layout::layout_commit_graph;
use kangentic_ui_hooks::format_bytes::format_bytes;
use kangentic_ui_hooks::ipc_error::{
    as_sentence_or, capitalize_first_word, describe_ipc_error, ipc_error_class_name,
    ipc_error_was_reported, ipc_failure_toast_fields_or,
};
use kangentic_ui_hooks::placeholder_title::is_placeholder_title;
use kangentic_ui_hooks::pr_pill_fit::choose_pr_pill_form;
use kangentic_ui_hooks::pr_state::{
    pr_card_presentation, pr_merge_readiness_tooltip, pr_pill_presentation, pr_state_presentation,
};
use kangentic_ui_hooks::stop_script_toast::stop_script_failure_body;
use kangentic_ui_hooks::update_notices::{
    NewUpdateToastState, lands_on_updates, new_since_version, new_update_toast_decision,
};
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::icon;
use serde_json::{Value, json};

use crate::check;

fn caught(case: &Case) -> CaughtError {
    case.argument(0)
}

fn text(case: &Case, index: usize) -> Option<String> {
    case.argument(index)
}

#[test]
fn reads_the_error_of_a_failed_call() {
    check("describe-ipc-error", |case| {
        describe_ipc_error(&caught(case), text(case, 1).as_deref())
    });
    check("ipc-error-class-name", |case| {
        ipc_error_class_name(&caught(case))
    });
    check("ipc-error-was-reported", |case| {
        ipc_error_was_reported(&caught(case))
    });
    check("ipc-failure-toast-fields", |case| {
        let (reason, sentence) = (text(case, 1), text(case, 2));
        let fields =
            ipc_failure_toast_fields_or(&caught(case), reason.as_deref(), sentence.as_deref());
        json!({ "message": fields.message, "reported": fields.reported })
    });
}

#[test]
fn a_toast_says_reported_only_for_what_the_core_sent() {
    let was_reported = |seen| {
        ipc_error_was_reported(&CaughtError {
            message: "No board".to_owned(),
            seen,
            ..CaughtError::default()
        })
    };
    assert!(was_reported(SeenByCore::Reported));
    assert!(!was_reported(SeenByCore::Seen));
    assert!(!was_reported(SeenByCore::No));
}

#[test]
fn writes_a_reason_as_a_sentence() {
    check("capitalize-first-word", |case| {
        capitalize_first_word(&case.argument::<String>(0))
    });
    check("as-sentence", |case| {
        as_sentence_or(&case.argument::<String>(0), text(case, 1).as_deref())
    });
}

#[test]
fn writes_sizes() {
    check("format-bytes", |case| format_bytes(case.argument(0)));
}

#[test]
fn knows_a_placeholder_title() {
    check("is-placeholder-title", |case| {
        is_placeholder_title(
            &text(case, 0).unwrap_or_default(),
            &case.argument::<String>(1),
        )
    });
}

#[test]
fn picks_what_fits_on_a_card() {
    check("choose-pr-pill-form", |case| {
        choose_pr_pill_form(case.argument(0))
    });
}

fn icon_name(shown: &IconData) -> &'static str {
    let names = [
        (icon::BAN, "Ban"),
        (icon::CIRCLE_CHECK, "CircleCheck"),
        (icon::CIRCLE_X, "CircleX"),
        (icon::CLOCK, "Clock"),
        (icon::GIT_MERGE, "GitMerge"),
        (icon::GIT_MERGE_CONFLICT, "GitMergeConflict"),
        (icon::GIT_PULL_REQUEST, "GitPullRequest"),
        (icon::GIT_PULL_REQUEST_CLOSED, "GitPullRequestClosed"),
        (icon::GIT_PULL_REQUEST_DRAFT, "GitPullRequestDraft"),
    ];
    names.iter().find(|(icon, _)| icon == shown).unwrap().1
}

fn shown(message: Option<Message>) -> String {
    message.map_or_else(String::new, |message| message.show())
}

#[test]
fn shows_the_state_of_a_pull_request() {
    check("pr-state-presentation", |case| {
        let badge = pr_state_presentation(case.argument(0), case.argument(1));
        json!({ "label": shown(badge.label), "badgeClass": badge.badge_class })
    });
    check("pr-pill-presentation", |case| {
        let pill = pr_pill_presentation(case.argument(0), case.argument(1));
        json!({ "glyph": icon_name(&pill.glyph), "toneClass": pill.tone_class, "pulse": pill.pulse })
    });
    check("pr-card-presentation", |case| {
        let card = pr_card_presentation(case.argument(0), case.argument(1));
        json!({
            "glyph": icon_name(&card.glyph),
            "toneClass": card.tone_class,
            "stateIcon": card.state_icon.as_ref().map(icon_name),
            "word": shown(card.word),
        })
    });
    check("pr-merge-readiness-tooltip", |case| {
        pr_merge_readiness_tooltip(case.argument(0), case.argument(1)).map(|message| message.show())
    });
}

#[test]
fn tells_of_a_new_version() {
    check("lands-on-updates", |case| {
        lands_on_updates(text(case, 0).as_deref(), &case.argument::<String>(1))
    });
    check("new-since-version", |case| {
        new_since_version(text(case, 0).as_deref(), &case.argument::<String>(1))
    });
    check("new-update-toast-decision", |case| {
        let state: Value = case.argument(0);
        let flag = |name: &str| state[name].as_bool().unwrap();
        let phase: UpdatePhase = serde_json::from_value(state["phase"].clone()).unwrap();
        new_update_toast_decision(NewUpdateToastState {
            config_loading: flag("configLoading"),
            phase: Some(phase),
            pending_version: state["pendingVersion"].as_str(),
            last_seen_release_notes_version: state["lastSeenReleaseNotesVersion"].as_str().unwrap(),
            page_open: flag("pageOpen"),
            landing: flag("landing"),
        })
    });
}

#[test]
fn says_why_a_stop_script_failed() {
    check("stop-script-failure-body", |case| {
        stop_script_failure_body(&case.argument::<String>(0), &case.argument(1))
    });
}

#[test]
fn lays_out_the_history() {
    check("layout-commit-graph", |case| {
        layout_commit_graph(&case.argument::<Vec<_>>(0))
    });
}
