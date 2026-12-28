use super::*;
use kangentic_port_fixtures::{Case, load};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

use crate::disk::MemoryDisk;
use crate::lock;
use crate::testing::{FakeAccess, FakeHost, Reply, outcome_of};

const PROJECT: &str = "/data/shells/lab";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Failure {
    host_path: String,
    reason: String,
}

#[test]
fn names_each_file_that_did_not_arrive() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "failed-attachments-noted") {
        let failure = |Failure { host_path, reason }| AttachmentCopyFailure { host_path, reason };
        let failures: Vec<_> = case
            .argument::<Vec<Failure>>(1)
            .into_iter()
            .map(failure)
            .collect();
        case.assert_returns(&with_failed_attachments_noted(
            &case.argument::<String>(0),
            &failures,
        ));
    }
}

fn host_of(case: &Case, index: usize) -> Option<FakeAccess> {
    let replies: Option<Vec<Reply>> = case.argument(index);
    replies.map(|replies| FakeAccess(Arc::new(FakeHost::new(replies))))
}

fn disk_of(files: &BTreeMap<String, String>) -> Arc<dyn Disk> {
    Arc::new(MemoryDisk::new(files))
}

fn asked(access: Option<FakeAccess>) -> serde_json::Value {
    json!(access.map(|access| access.0.asked()).unwrap_or_default())
}

#[tokio::test]
async fn copies_what_the_host_lacks() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "copy-attachments") {
        let access = host_of(&case, 2);
        let hosts = ProjectHosts::for_tests(access.clone());
        let project: Option<String> = case.argument(0);
        let (disk, paths) = (disk_of(case.files()), case.argument::<Vec<String>>(1));
        let failures =
            copy_attachments_to_host(&hosts, &disk, project.as_deref(), &paths, None, COPY_BUDGET)
                .await;
        let mut result = outcome_of(&failures);
        result.insert("asked".to_owned(), asked(access));
        case.assert_returns(&result);
    }
}

#[tokio::test]
async fn a_prompt_says_which_file_is_not_there() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "attachments-on-host") {
        let access = host_of(&case, 1);
        let hosts = ProjectHosts::for_tests(access.clone());
        let paths = [format!("{PROJECT}/.app/a.png")];
        let disk = disk_of(case.files());
        let text =
            with_attachments_on_host(&hosts, &disk, Some(PROJECT), &paths, case.argument(0), None)
                .await;
        let variables = text
            .unwrap()
            .map_or_else(|| json!({}), |text| json!({ "attachments": text }));
        let mut result = outcome_of(&Ok(variables));
        result.insert("asked".to_owned(), asked(access));
        case.assert_returns(&result);
    }
}

// From `tests/unit/remote-prompt-paths.test.ts`.

fn four_files() -> (Arc<dyn Disk>, Vec<String>) {
    let paths: Vec<String> = (0..4)
        .map(|index| format!("{PROJECT}/.app/{index}.txt"))
        .collect();
    let files = paths
        .iter()
        .map(|path| (path.clone(), "words".to_owned()))
        .collect();
    (disk_of(&files), paths)
}

fn slow_host(takes: Duration) -> FakeAccess {
    let sizes = Reply {
        stdout: Some("KG:size:1:-\nKG:size:2:-\nKG:size:3:-\nKG:size:4:-\n".to_owned()),
        ..Reply::default()
    };
    let mut host = FakeHost::new(vec![sizes, Reply::default()]);
    host.takes = takes;
    FakeAccess(Arc::new(host))
}

#[tokio::test(start_paused = true)]
async fn copies_three_files_at_a_time() {
    let access = slow_host(Duration::from_millis(20));
    let hosts = ProjectHosts::for_tests(Some(access.clone()));
    let (disk, paths) = four_files();
    let failures =
        copy_attachments_to_host(&hosts, &disk, Some(PROJECT), &paths, None, COPY_BUDGET).await;
    assert_eq!(failures.unwrap(), []);
    assert_eq!(access.0.asked().len(), 9);
    assert_eq!(lock(&access.0.at_once).1, 3);
}

#[tokio::test(start_paused = true)]
async fn a_copy_that_runs_out_of_time_names_every_file_left() {
    let access = slow_host(Duration::from_millis(60));
    let hosts = ProjectHosts::for_tests(Some(access));
    let (disk, paths) = four_files();
    let budget = Duration::from_millis(30);
    let failures =
        copy_attachments_to_host(&hosts, &disk, Some(PROJECT), &paths, None, budget).await;
    // The first three have one chunk each on its way as the time ends, and only a chunk is ever stopped.
    let failures = failures.unwrap();
    let late: Vec<_> = failures
        .iter()
        .map(|failure| (failure.host_path.as_str(), failure.reason.as_str()))
        .collect();
    let reason = "Copying /home/dev/lab/.app/3.txt ran out of time.";
    assert_eq!(late, [("/home/dev/lab/.app/3.txt", reason)]);
}

#[tokio::test]
async fn a_callers_stop_fails_every_file() {
    let hosts = ProjectHosts::for_tests(Some(slow_host(Duration::ZERO)));
    let (disk, paths) = four_files();
    let stop = || Some(HostError::refusal("The move was replaced."));
    let failures = copy_attachments_to_host(
        &hosts,
        &disk,
        Some(PROJECT),
        &paths,
        Some(&stop),
        COPY_BUDGET,
    )
    .await
    .unwrap();
    assert_eq!(failures.len(), 4);
    assert!(
        failures
            .iter()
            .all(|failure| failure.reason == "The move was replaced.")
    );
}
