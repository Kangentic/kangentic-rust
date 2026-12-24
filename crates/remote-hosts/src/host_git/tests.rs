use super::*;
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
        timeout_ms: Option<f64>,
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

fn as_strs(texts: &[String]) -> Vec<&str> {
    texts.iter().map(String::as_str).collect()
}

async fn call_git(git: &HostGit, call: GitCall) -> Result<Value> {
    Ok(match call {
        GitCall::Run { args, timeout_ms } => {
            let result = git.run(&as_strs(&args), timeout_ms).await?;
            json!({ "code": result.code, "stdout": summed(&result.stdout), "stderr": result.stderr })
        }
        GitCall::Object { name, known, max } => match git.read_object(&name, known.as_deref(), max).await? {
            RemoteObject::Blob { object_id, bytes } => {
                json!({ "kind": "blob", "objectId": object_id, "bytes": summed(&bytes) })
            }
            RemoteObject::Unchanged { object_id } => json!({ "kind": "unchanged", "objectId": object_id }),
            RemoteObject::TooLarge { object_id, size } => {
                json!({ "kind": "too-large", "objectId": object_id, "size": size })
            }
            RemoteObject::Missing => json!({ "kind": "missing" }),
        },
        GitCall::File { path, max } => match git.read_working_file(&path, max).await? {
            RemoteWorkingFile::Bytes { bytes, mtime_ms } => {
                json!({ "kind": "bytes", "bytes": summed(&bytes), "mtimeMs": mtime_ms })
            }
            RemoteWorkingFile::TooLarge { size, mtime_ms } => {
                json!({ "kind": "too-large", "size": size, "mtimeMs": mtime_ms })
            }
            RemoteWorkingFile::Missing => json!({ "kind": "missing" }),
        },
        GitCall::Fingerprint => git.fingerprint().await?.into(),
        GitCall::Count { paths } => {
            let counts = git.count_untracked(&as_strs(&paths)).await?;
            let shown =
                |count: RemoteLineCount| json!({ "insertions": count.insertions, "binary": count.binary });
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
    let resolver = RemoteGitResolver {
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
                Some(git) => json!(outcome_of(&git.fingerprint().await)),
                None => Value::Null,
            });
        }
        case.assert_returns(&json!({ "found": found, "asked": *lock(&asked) }));
    }
}
