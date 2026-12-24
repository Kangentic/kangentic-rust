//! The cases of `tests/unit/artifacts-chip.test.ts`, and those of `agentDrawerHeight` in
//! `tests/unit/artifact-agent-drawer.test.ts`.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use kangentic_shared_types::{LocalArtifactSummary, TaskArtifact};
use kangentic_ui_artifacts::artifacts::artifacts_chip::{only_artifact_id, task_artifact_count};
use kangentic_ui_artifacts::artifacts::view::artifact_agent_drawer::{
    AGENT_DRAWER_DEFAULT_HEIGHT, AGENT_DRAWER_MIN_HEIGHT, agent_drawer_height,
};
use serde_json::json;

const STAMP: &str = "2026-12-01T00:00:00.000Z";
const URL: &str = "https://example.test/";

fn link() -> Vec<TaskArtifact> {
    let link = json!([{ "url": URL, "name": null, "source": "manual", "added_at": STAMP }]);
    serde_json::from_value(link).unwrap()
}

fn summary(id: &str, original_url: Option<&str>) -> Vec<LocalArtifactSummary> {
    let summary = json!([{
        "id": id,
        "name": "Pricing",
        "kind": "page",
        "latestVersion": 1,
        "originalKind": original_url.map(|_| "web"),
        "originalUrl": original_url,
        "published": null,
        "createdAt": STAMP,
        "updatedAt": STAMP,
    }]);
    serde_json::from_value(summary).unwrap()
}

#[test]
fn a_task_with_one_local_artifact_opens_on_it() {
    let own = summary("own", None);
    assert_eq!(task_artifact_count(&[], &own), 1);
    assert_eq!(only_artifact_id(&[], &own).as_deref(), Some("own"));
}

#[test]
fn a_link_and_its_copy_count_once_and_the_copy_opens() {
    let copy = summary("copy", Some(URL));
    assert_eq!(task_artifact_count(&link(), &copy), 1);
    assert_eq!(only_artifact_id(&link(), &copy).as_deref(), Some("copy"));
}

#[test]
fn a_lone_link_with_no_copy_opens_the_overview() {
    assert_eq!(task_artifact_count(&link(), &[]), 1);
    assert_eq!(only_artifact_id(&link(), &[]), None);
}

#[test]
fn a_drawer_height_that_is_no_number_is_the_usual_one() {
    for unset in [None, Some(f64::NAN), Some(f64::INFINITY)] {
        assert_eq!(agent_drawer_height(unset), AGENT_DRAWER_DEFAULT_HEIGHT);
    }
    assert_eq!(agent_drawer_height(Some(10.0)), AGENT_DRAWER_MIN_HEIGHT);
    assert_eq!(agent_drawer_height(Some(333.4)), 333.0);
}
