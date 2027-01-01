use super::*;
use kangentic_config::config::{HostTeamProblem, log_has_details_reason, team_not_applied_warning};
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::{Value, json};
use std::future::ready;
use std::sync::Mutex;

use crate::lock;

#[test]
fn names_the_team_file_on_the_host() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "team-file-path") {
        case.assert_returns(&host_team_file_path(&case.argument::<String>(0)));
    }
}

#[test]
fn says_what_the_original_says() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "team-messages") {
        case.assert_returns(&[
            HostTeamProblem::Unreachable.reason().english(),
            HostTeamProblem::TooLarge.reason().english(),
            HostTeamProblem::Pending.reason().english(),
            HostTeamProblem::WriteFailed.reason().english(),
            log_has_details_reason().english(),
            team_not_applied_warning("Why.").english(),
        ]);
    }
}

fn status(snapshot: &HostTeamSnapshot) -> &'static str {
    match snapshot {
        HostTeamSnapshot::Missing => "missing",
        HostTeamSnapshot::Present(_) => "present",
        HostTeamSnapshot::TooLarge => "too-large",
        HostTeamSnapshot::Unreachable(_) => "unreachable",
    }
}

#[test]
fn a_file_that_may_be_cut_short_is_too_large() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "classify-team-read") {
        let content = case
            .argument::<Option<usize>>(1)
            .map(|length| case.argument::<String>(2).repeat(length));
        let read = ReadFileResult {
            exists: case.argument(0),
            content,
        };
        case.assert_returns(&status(&classify_host_team_read(read)));
    }
}

/// An answer, or the words of a failure.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Said<T> {
    Throws { throws: String },
    Answer(T),
}

impl<T: Send + 'static> Said<T> {
    fn later(self) -> Later<Result<T>> {
        Box::pin(ready(match self {
            Self::Throws { throws } => Err(HostError::new(throws)),
            Self::Answer(answer) => Ok(answer),
        }))
    }
}

#[derive(Default)]
struct Host {
    read: Option<Said<ReadFileResult>>,
    write: Option<Said<HostWriteResult>>,
    asked: Mutex<Vec<Value>>,
}

impl RemoteTeamFileHost for Host {
    fn read_file(
        &self,
        host_id: &str,
        path: &str,
        max_bytes: usize,
    ) -> Later<Result<ReadFileResult>> {
        lock(&self.asked).push(json!([host_id, path, max_bytes]));
        self.read.clone().unwrap().later()
    }

    fn write_files(
        &self,
        host_id: &str,
        files: Vec<HostFileWrite>,
    ) -> Later<Result<HostWriteResult>> {
        lock(&self.asked).push(json!([host_id, files]));
        self.write.clone().unwrap().later()
    }
}

fn as_host(host: &Host, is_set: bool) -> Option<&dyn RemoteTeamFileHost> {
    is_set.then_some(host)
}

#[tokio::test]
async fn reads_the_team_file() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "read-team-file") {
        let read: Option<Said<ReadFileResult>> = case.argument(0);
        let is_set = read.is_some();
        let host = Host {
            read,
            ..Host::default()
        };
        let snapshot = read_host_team_file(
            as_host(&host, is_set),
            "host-1",
            "/home/dev/lab/kangentic.json",
        )
        .await;
        let mut shown = json!({ "status": status(&snapshot) });
        match snapshot {
            HostTeamSnapshot::Present(content) => shown["content"] = content.into(),
            HostTeamSnapshot::Unreachable(Some(error)) => shown["error"] = error.message().into(),
            _ => {}
        }
        shown["asked"] = json!(*lock(&host.asked));
        case.assert_returns(&shown);
    }
}

#[tokio::test]
async fn writes_the_team_file_only_over_the_text_it_knows() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "write-team-file") {
        let write: Option<Said<HostWriteResult>> = case.argument(1);
        let is_set = write.is_some();
        let host = Host {
            write,
            ..Host::default()
        };
        let expected: Option<String> = case.argument(0);
        let written = write_host_team_file(
            as_host(&host, is_set),
            "host-1",
            "/k.json",
            "{}",
            expected.as_deref(),
        )
        .await;
        let written = match written {
            HostTeamWriteResult::Written => json!("written"),
            HostTeamWriteResult::Conflict => json!("conflict"),
            HostTeamWriteResult::Error(None) => json!({ "status": "error" }),
            HostTeamWriteResult::Error(Some(error)) => {
                json!({ "status": "error", "error": error.message() })
            }
        };
        case.assert_returns(&json!({ "written": written, "asked": *lock(&host.asked) }));
    }
}
