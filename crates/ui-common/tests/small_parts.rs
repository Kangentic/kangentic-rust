//! The picture of a QR code beside the original's, what a title is asked for with, and the words for a host's connection, with the cases of
//! `tests/unit/host-status-copy.test.ts`.

use kangentic_core_link::Request;
use kangentic_i18n::{Locale, set_language};
use kangentic_port_fixtures::load;
use kangentic_shared_domain::remote::{HOST_CONNECTION_NOT_UP, host_held_sentence};
use kangentic_shared_types::AgentSummarizeInput;
use kangentic_ui_common::i18n::catalog_cache::CachePerCatalogBy;
use kangentic_ui_common::i18n::host_status_copy::describe_host_link_detail;
use kangentic_ui_common::messages::Summarize;
use kangentic_ui_common::qr_image::qr_pixels;
use serde_json::json;

#[test]
fn a_qr_code_has_the_pixels_of_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "qr-pixels") {
        let pixels = qr_pixels(&case.argument::<String>(0), case.argument(1)).expect("a code");
        let row = |row: &Vec<bool>| {
            row.iter()
                .map(|is_dark| if *is_dark { '#' } else { '.' })
                .collect()
        };
        case.assert_returns(&pixels.iter().map(row).collect::<Vec<String>>());
    }
    assert!(qr_pixels("", 220).is_err());
    assert!(qr_pixels(&"x".repeat(3000), 220).is_err());
}

/// `window.electronAPI.agent.summarize({ prompt, projectId })` of `NameFromPromptButton.tsx`.
#[test]
fn a_title_is_asked_for_with_a_project_or_with_none() {
    let ask = |project_id: Option<&str>| {
        let input = AgentSummarizeInput {
            prompt: "Fix it".to_owned(),
            project_id: Some(project_id.map(str::to_owned)),
            task_id: None,
        };
        serde_json::to_value(Summarize { input }).expect("a message")
    };
    assert_eq!(Summarize::NAME, "agent:summarize");
    assert_eq!(
        ask(None),
        json!({ "input": { "prompt": "Fix it", "projectId": null } })
    );
    assert_eq!(
        ask(Some("one")),
        json!({ "input": { "prompt": "Fix it", "projectId": "one" } })
    );
}

/// One test, because the language is the whole program's.
#[test]
fn a_reason_of_a_host_is_in_the_language_of_the_user() {
    let describe = |detail: &str| describe_host_link_detail(Some(detail)).expect("words");
    assert_eq!(describe_host_link_detail(None), None);
    let ssh_error = "ssh: connect to host lab port 22: Connection timed out";
    assert_eq!(describe(ssh_error), ssh_error);
    let held = host_held_sentence("Build box");
    let shown = "This host is in use by another Kangentic installation (Build box).";
    assert_eq!(describe(&held), shown);
    assert_eq!(describe(&format!("the peer hung up: {held}")), shown);
    assert!(describe(&host_held_sentence("PC (work)")).contains("(PC (work))"));
    assert_eq!(
        describe(HOST_CONNECTION_NOT_UP),
        "The connection has not come up."
    );

    // What was made in one language is made again in the next.
    let cache = CachePerCatalogBy::new(|detail: &str| describe_host_link_detail(Some(detail)));
    assert_eq!(cache.get(&held).as_deref(), Some(shown));
    set_language(Locale::ZhCn);
    let described = describe(&held);
    assert!(described.contains("Build box"));
    assert!(!described.contains("in use by another Kangentic installation"));
    assert_eq!(cache.get(&held), Some(described));
}
