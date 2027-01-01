use super::*;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::restart_policy::UtilityRestartPolicy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_git_core::diff::diff_service::DiffService;
use kangentic_git_core::diff::line_count::line_count_client::line_count_policy_options;
use kangentic_git_core::{Git, GitParts};
use kangentic_port_fixtures::load;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::HostCommandResult;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Mutex;

use crate::lock;
use crate::testing::{FakeAccess, FakeHost, Reply, outcome_of, sum};

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum GitCall {
    Run {
        args: Vec<String>,
        timeout_ms: Option<u64>,
    },
    Object {
        name: String,
        known: Option<String>,
        max: u64,
    },
    File {
        path: String,
        max: u64,
    },
    Fingerprint,
    Count {
        paths: Vec<String>,
    },
}

fn summed(bytes: &[u8]) -> String {
    format!("{}:{}", bytes.len(), sum(bytes))
}

fn object_options(known_object_id: Option<String>, max_bytes: u64) -> GitObjectReadOptions {
    GitObjectReadOptions {
        known_object_id,
        max_bytes,
    }
}

async fn call_git(git: &HostGit, call: GitCall) -> Result<Value> {
    Ok(match call {
        GitCall::Run { args, timeout_ms } => {
            let result = git
                .git(&args, timeout_ms.map(Duration::from_millis))
                .await?;
            json!({ "code": result.code, "stdout": summed(&result.stdout), "stderr": result.stderr })
        }
        GitCall::Object { name, known, max } => {
            match git.object(&name, &object_options(known, max)).await? {
                GitObjectRead::Blob { object_id, bytes } => {
                    json!({ "kind": "blob", "objectId": object_id, "bytes": summed(&bytes) })
                }
                GitObjectRead::Unchanged { object_id } => {
                    json!({ "kind": "unchanged", "objectId": object_id })
                }
                GitObjectRead::TooLarge { object_id, size } => {
                    json!({ "kind": "too-large", "objectId": object_id, "size": size })
                }
                GitObjectRead::Missing => json!({ "kind": "missing" }),
            }
        }
        GitCall::File { path, max } => match git.working_file(&path, max).await? {
            RemoteWorkingFile::Bytes { bytes, mtime_ms } => {
                json!({ "kind": "bytes", "bytes": summed(&bytes), "mtimeMs": mtime_ms as u64 })
            }
            RemoteWorkingFile::TooLarge { size, mtime_ms } => {
                json!({ "kind": "too-large", "size": size, "mtimeMs": mtime_ms as u64 })
            }
            RemoteWorkingFile::Missing => json!({ "kind": "missing" }),
        },
        GitCall::Fingerprint => git.state().await?.into(),
        GitCall::Count { paths } => {
            let counts = git.count(&paths).await?;
            let shown = |count: RemoteLineCount| json!({ "insertions": count.insertions, "binary": count.binary });
            counts.into_iter().map(shown).collect()
        }
    })
}

// runs-here: the host answers from a list, and no git starts.
#[tokio::test]
async fn reads_a_hosts_git_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-git") {
        let access = FakeAccess(Arc::new(FakeHost::new(case.argument::<Vec<Reply>>(1))));
        let git = HostGit {
            access: Arc::new(access.clone()),
            host_directory: "/home/dev/lab".to_owned(),
        };
        let mut result = outcome_of(&call_git(&git, case.argument(0)).await);
        result.insert("asked".to_owned(), json!(access.0.asked()));
        case.assert_returns(&result);
    }
}

type Asked = Arc<Mutex<Vec<Value>>>;

/// A host that is never there.
struct Unreachable {
    host_id: String,
    asked: Asked,
}

impl HostCommandAccess for Unreachable {
    fn run_command(&self, request: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        lock(&self.asked).push(json!([self.host_id, request.cwd]));
        Box::pin(std::future::ready(Err(unavailable("no"))))
    }
}

#[tokio::test]
async fn a_folder_belongs_to_the_project_with_the_longest_path() {
    let project = |path: &str, host_id: &str, host_path: &str| RemoteProjectFolder {
        path: path.to_owned(),
        remote: ProjectRemote {
            host_id: host_id.to_owned(),
            path: host_path.to_owned(),
        },
    };
    let projects = vec![
        project("/data/shells/lab", "host-1", "/home/dev/lab"),
        project("/data/shells/lab/inner", "host-2", "/srv/inner/"),
        project("/data/shells/\u{e9}", "host-3", "/srv/e"),
        project("/data/shells/lab", "host-4", "/again"),
    ];
    let asked = Asked::default();
    let hosts = asked.clone();
    let resolver = HostGitLookup {
        remote_projects: Arc::new(move || Ok(projects.clone())),
        access: Arc::new(move |host_id| {
            Arc::new(Unreachable {
                host_id: host_id.to_owned(),
                asked: hosts.clone(),
            })
        }),
        platform: Platform::Linux,
    };
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-git-folders") {
        let mut found = Vec::new();
        for directory in case.argument::<Vec<String>>(0) {
            found.push(match resolver.runner_for(&directory).unwrap() {
                Some(git) => json!(outcome_of(&git.state().await)),
                None => Value::Null,
            });
        }
        case.assert_returns(&json!({ "found": found, "asked": *lock(&asked) }));
    }
}

#[tokio::test]
async fn projects_that_cannot_be_read_never_put_a_folder_on_this_computer() {
    let lookup = |projects: fn() -> Result<Vec<RemoteProjectFolder>>| {
        let lookup = HostGitLookup {
            remote_projects: Arc::new(projects),
            access: Arc::new(|_| panic!("no host is asked")),
            platform: Platform::Linux,
        };
        (lookup.resolver())("/data/shells/lab")
    };
    assert!(lookup(|| Ok(Vec::new())).is_none());
    let git = lookup(|| Err(HostError::new("the database is locked"))).unwrap();
    let options = object_options(None, 1);
    let failures = [
        git.run(&[], None).await.err(),
        git.read_object("HEAD:a", &options).await.err(),
        git.read_working_file("a", 1).await.err(),
        git.count_untracked(&[]).await.err(),
        git.fingerprint().await.err(),
    ];
    for failure in failures {
        let failure = failure.unwrap();
        assert!(
            matches!(failure, GitError::RemoteUnavailable(_)),
            "{failure:?}"
        );
        assert_eq!(failure.to_string(), "the database is locked");
    }
}

/// The parts of a `Git` that is only ever asked about another computer.
struct NothingHere;

impl Processes for NothingHere {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        panic!("{command} was started on this computer")
    }

    fn signal(&self, _: SignalTarget, _: Option<Signal>) -> std::result::Result<(), SignalError> {
        panic!("nothing is ended")
    }
}

impl Telemetry for NothingHere {
    fn track_event(&self, _: &str, _: serde_json::Map<String, Value>) {}

    fn report_handled_error(&self, _: HandledError) {}

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

impl ErrorReports for NothingHere {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        false
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn git_of_another_computer() -> Git {
    let policy = UtilityRestartPolicy::new(
        line_count_policy_options(),
        Arc::new(NothingHere),
        Arc::default(),
    );
    Git::new(GitParts {
        off_main: Arc::new(OffMain::new(Arc::new(NothingHere), Platform::Linux, None)),
        files: Arc::new(SystemFiles),
        platform: Platform::Linux,
        environment: Arc::new(Default::default),
        current_directory: Arc::new(|| None),
        look_up: Arc::new(|_| Box::pin(async { panic!("no program is looked for") })),
        clock: Arc::new(SystemClock),
        reports: Arc::new(NothingHere),
        start_line_count_worker: Arc::new(|| panic!("no worker starts")),
        line_count_policy: policy,
        resolve_shell_launch: Arc::new(|_| panic!("no shell starts")),
    })
}

// runs-here: whatever would start a program panics.
#[tokio::test]
async fn projects_that_cannot_be_read_never_show_an_empty_file() {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().to_str().unwrap().to_owned();
    let git = git_of_another_computer();
    let lookup = HostGitLookup {
        remote_projects: Arc::new(|| Err(HostError::new("the database is locked"))),
        access: Arc::new(|_| panic!("no host is asked")),
        platform: Platform::Linux,
    };
    git.set_remote_git_resolver(Some(lookup.resolver()));
    let diffs = DiffService::new(git, project.clone());
    for status in ["A", "M", "D"] {
        let input = json!({
            "projectPath": project, "baseBranch": "main", "filePath": "a.txt", "status": status, "scope": "staged",
        });
        let shown = diffs
            .get_file_content(&serde_json::from_value(input).unwrap())
            .await;
        assert_eq!(
            shown.unwrap_err().to_string(),
            "the database is locked",
            "{status}"
        );
    }
    let input = json!({
        "projectPath": project, "baseBranch": "main", "filePath": "a.txt", "status": "A", "scope": "working",
    });
    let shown = diffs
        .get_file_content(&serde_json::from_value(input).unwrap())
        .await;
    assert_eq!(shown.unwrap_err().to_string(), "the database is locked");
}

#[tokio::test]
async fn a_host_that_is_away_is_the_error_git_readers_know() {
    let git: Arc<dyn RemoteGitRunner> = Arc::new(HostGit {
        access: Arc::new(Unreachable {
            host_id: "host-1".to_owned(),
            asked: Asked::default(),
        }),
        host_directory: "/home/dev/lab".to_owned(),
    });
    let paths = ["a".to_owned()];
    let options = object_options(None, 1);
    let failures = [
        git.run(&[], None).await.err(),
        git.read_object("HEAD:a", &options).await.err(),
        git.read_working_file("a", 1).await.err(),
        git.count_untracked(&paths).await.err(),
        git.fingerprint().await.err(),
    ];
    for failure in failures {
        let failure = failure.unwrap();
        assert!(
            matches!(failure, GitError::RemoteUnavailable(_)),
            "{failure:?}"
        );
        assert_eq!(failure.to_string(), "no");
    }
}
