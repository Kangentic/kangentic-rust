//! The app's own hosts of a start, over a made-up host. What a start does with them is in `engine.rs`, and what
//! the original's functions answer is proven in `kangentic-remote-hosts`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_remote_hosts::error::{HostError, Result};
use kangentic_remote_hosts::files::host_file_sync::{HostFileSyncDeps, HostFileSyncs};
use kangentic_remote_hosts::files::host_files::HostFiles;
use kangentic_remote_hosts::files::host_transfer::{HostAccess, HostCommandAccess, ProjectHosts};
use kangentic_remote_hosts::report::RemoteReporters;
use kangentic_remote_hosts::sessions::host_agent_probe::{HostAgentProbe, HostAgentStatus};
use kangentic_remote_hosts::sessions::remote_launch::{LaunchHosts, RemoteLaunchResolver};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, HostFileWrite, HostInfo, HostWriteResult,
    JsonPatchRequest, JsonPatchResult, PathPresence, ReadFileResult, RemoveFilesResult,
};
use kangentic_shared_types::{ProjectRemote, SpawnRemote};
use kangentic_transition_engine::transition_engine::{LaunchAgent, ProjectStartHosts, StartHosts};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::cleanup_world::SentReports;
use super::engine::{AgentFacts, Notes, cli_targets, fake_agent};
use super::harness::{CountedStamps, wait_for};

const HOST: &str = "host-1234567";
const HOST_FOLDER: &str = "/home/dev/project";

/// One host with one file in the user's home.
struct FakeHost {
    /// This computer's folder for the project.
    project: String,
    mirror: String,
    file: Mutex<String>,
    is_removed: bool,
    /// Whether its files cannot be read.
    reads_fail: bool,
}

fn now<T: Send + 'static>(value: T) -> Later<Result<T>> {
    Box::pin(async { Ok(value) })
}

struct FilesOf(Arc<FakeHost>);

impl HostCommandAccess for FilesOf {
    fn run_command(&self, _: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        unreachable!("no test runs a command")
    }
}

impl HostFiles for FilesOf {
    fn read_file(&self, host_path: &str) -> Later<Result<ReadFileResult>> {
        assert_eq!(host_path, "/home/dev/.fake.json");
        if self.0.reads_fail {
            let cause = HostError::refusal("the host went to sleep");
            let failure = HostError::new("the file could not be read").with_cause(cause);
            return Box::pin(async { Err(failure) });
        }
        now(ReadFileResult {
            exists: true,
            content: Some(self.0.file.lock().unwrap().clone()),
        })
    }

    fn json_patch(&self, _: &JsonPatchRequest) -> Later<Result<JsonPatchResult>> {
        unreachable!("a start sends whole files")
    }

    fn write_files(&self, files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>> {
        *self.0.file.lock().unwrap() = files[0].content.clone();
        now(HostWriteResult {
            written: 1,
            conflicts: None,
        })
    }

    fn remove_files_as(
        &self,
        _: Vec<String>,
        _: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        unreachable!("no test removes a file")
    }

    fn presence_of(&self, _: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        unreachable!("a start does not look for files")
    }
}

struct Hosts(Arc<FakeHost>);

impl LaunchHosts for Hosts {
    fn remote_of_project_path(&self, project_path: &str) -> Result<Option<ProjectRemote>> {
        Ok(self.0.remote_of(project_path))
    }

    fn host_info(&self, _: &str) -> Later<Result<HostInfo>> {
        now(HostInfo {
            home: "/home/dev".to_owned(),
            shell_path: "/usr/bin/fish".to_owned(),
            shell_name: "fish".to_owned(),
        })
    }

    fn files(&self, _: &str) -> Arc<dyn HostFiles> {
        Arc::new(FilesOf(Arc::clone(&self.0)))
    }

    fn home_mirror(&self, _: &str) -> String {
        self.0.mirror.clone()
    }

    fn probe_agent(&self, _: &str, _: &str) -> Later<HostAgentProbe> {
        Box::pin(async {
            HostAgentProbe {
                status: HostAgentStatus::Found,
                version: None,
                detail: None,
            }
        })
    }

    fn host_name(&self, _: &str) -> Result<Option<String>> {
        Ok(Some("Lab box".to_owned()))
    }

    fn is_host_removed(&self, _: &str) -> Result<bool> {
        Ok(self.0.is_removed)
    }

    fn is_host_updating(&self, _: &str) -> bool {
        false
    }
}

impl FakeHost {
    fn remote_of(&self, project_path: &str) -> Option<ProjectRemote> {
        (project_path == self.project).then(|| ProjectRemote {
            host_id: HOST.to_owned(),
            path: HOST_FOLDER.to_owned(),
        })
    }
}

/// The host, and the app's way to it.
fn hosts_in(folder: &Path, is_removed: bool) -> (Arc<FakeHost>, ProjectStartHosts) {
    hosts_that(folder, is_removed, false)
}

fn hosts_that(
    folder: &Path,
    is_removed: bool,
    reads_fail: bool,
) -> (Arc<FakeHost>, ProjectStartHosts) {
    let platform = Platform::current();
    let path_of = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    let host = Arc::new(FakeHost {
        project: path_of("project"),
        mirror: path_of("mirror"),
        file: Mutex::new("{}".to_owned()),
        is_removed,
        reads_fail,
    });
    let reports: Arc<dyn ErrorReports> = Arc::new(SentReports::default());
    let (projects, files) = (Arc::clone(&host), Arc::clone(&host));
    let hosts = ProjectStartHosts {
        resolver: Some(RemoteLaunchResolver {
            hosts: Arc::new(Hosts(Arc::clone(&host))),
            platform,
        }),
        hosts: ProjectHosts {
            platform,
            remote_of_project: Arc::new(move |path| Ok(projects.remote_of(path))),
            access: Arc::new(|_| None),
        },
        files: HostFileSyncs::new(HostFileSyncDeps {
            files: Arc::new(move |_| Arc::new(FilesOf(Arc::clone(&files)))),
            disk: Arc::new(SystemFiles),
            platform,
            clock: Arc::new(|| 0),
            log: Arc::new(|_| ()),
            reporter: Arc::new(RemoteReporters::new(&reports)),
        }),
        disk: Arc::new(SystemFiles),
        cli_targets: cli_targets(platform),
    };
    (host, hosts)
}

fn agent(facts: serde_json::Value) -> (Notes, std::rc::Rc<dyn LaunchAgent>) {
    let (facts, notes): (AgentFacts, _) =
        (serde_json::from_value(facts).unwrap(), Notes::new(None));
    let agent = fake_agent("fake", facts, &notes, &CountedStamps::default());
    (notes, agent)
}

#[test]
fn a_project_on_a_host_starts_there_with_its_files() {
    let folder = tempfile::tempdir().unwrap();
    let (host, hosts) = hosts_in(folder.path(), false);
    let (notes, agent) = agent(json!({ "remoteCliName": "fake", "hostFiles": true }));
    let project = host.project.as_str();
    wait_for(async {
        assert!(
            hosts
                .runs_on_host(Some(project), project, &*agent)
                .await
                .unwrap()
        );
        let cli = hosts.find_cli(Some(project), project, &*agent, Some("/other/fake"));
        let cli = cli.await.unwrap().unwrap();
        assert_eq!((cli.cli_path.as_str(), cli.version), ("fake", None));
        let remote = SpawnRemote {
            host_id: HOST.to_owned(),
            cwd: HOST_FOLDER.to_owned(),
            shell_name: "fish".to_owned(),
        };
        assert_eq!(cli.remote, Some(remote));
        assert!(notes.entries().is_empty(), "this computer was looked at");

        let place = cli.cli_target.as_ref().map(CliTarget::place);
        assert!(place.is_some_and(CliPlace::is_ssh));
        let pulled = hosts.pull_files(agent.remote_files(), project, place);
        let pulled = pulled.await.unwrap().unwrap();
        let copy = Path::new(&host.mirror).join(".fake.json");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "{}");
        std::fs::write(&copy, r#"{"trusted":true}"#).unwrap();
        pulled.push("session-1").await.unwrap();
        assert_eq!(*host.file.lock().unwrap(), r#"{"trusted":true}"#);

        // Someone else wrote it after this start read it.
        let pulled = hosts.pull_files(agent.remote_files(), project, place);
        let pulled = pulled.await.unwrap().unwrap();
        std::fs::write(&copy, r#"{"trusted":false}"#).unwrap();
        *host.file.lock().unwrap() = r#"{"other":1}"#.to_owned();
        let refused = pulled.push("session-2").await.unwrap_err();
        assert_eq!(
            refused.error().name.as_deref(),
            Some("HostFileChangedError")
        );
        assert_eq!(*host.file.lock().unwrap(), r#"{"other":1}"#);
    });
}

#[test]
fn a_host_that_takes_no_start_is_a_refusal() {
    let folder = tempfile::tempdir().unwrap();
    for (is_removed, facts, name) in [
        (
            true,
            json!({ "remoteCliName": "fake" }),
            "RemoteHostRemovedError",
        ),
        (false, json!({}), "RemoteAgentUnsupportedError"),
    ] {
        let (host, hosts) = hosts_in(folder.path(), is_removed);
        let (_, agent) = agent(facts);
        let project = host.project.as_str();
        let error = wait_for(hosts.find_cli(Some(project), project, &*agent, None)).unwrap_err();
        assert_eq!(error.error().name.as_deref(), Some(name));
        assert!(
            error.facts().is_user_configuration,
            "{name} would be reported"
        );
    }
}

#[test]
fn any_other_project_starts_on_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    let (host, hosts) = hosts_in(folder.path(), false);
    let project = folder.path().to_str().unwrap();
    wait_for(async {
        let (notes, installed) = agent(json!({ "hostFiles": true }));
        assert!(
            !hosts
                .runs_on_host(Some(project), project, &*installed)
                .await
                .unwrap()
        );
        let cli = hosts.find_cli(Some(project), project, &*installed, Some("/other/fake"));
        let cli = cli.await.unwrap().unwrap();
        assert_eq!(cli.cli_path, "/usr/bin/fake");
        assert_eq!(cli.version.as_deref(), Some("1.2.3"));
        assert_eq!((cli.cli_target, cli.remote), (None, None));
        assert_eq!(notes.entries(), [json!(["detect", "/other/fake"])]);
        let pulled = hosts.pull_files(installed.remote_files(), project, None);
        assert!(pulled.await.unwrap().is_none());

        let (_, missing) =
            agent(json!({ "cli": { "found": false, "path": null, "version": null } }));
        let cli = hosts.find_cli(None, project, &*missing, None);
        assert_eq!(cli.await.unwrap(), None);
    });
    assert!(
        hosts
            .script_runner(Some(project), project)
            .unwrap()
            .is_none()
    );
    assert!(hosts.script_runner(None, project).unwrap().is_none());
    let on_host = hosts.script_runner(Some(&host.project), &host.project);
    assert!(on_host.unwrap().is_some());
}

/// The text is the original's: `withFailedAttachmentsNoted`, for a host that is not set up.
#[test]
fn a_file_that_cannot_get_to_the_host_is_noted() {
    let folder = tempfile::tempdir().unwrap();
    let (host, hosts) = hosts_in(folder.path(), false);
    let paths = [format!("{}/a.png", host.project)];
    let signal = CancellationToken::new();
    let text_for = |project: &str| {
        let text = Some("\na.png".to_owned());
        wait_for(hosts.attachments_on_host(Some(project), &paths, text, &signal)).unwrap()
    };
    let noted = text_for(&host.project).unwrap();
    assert!(
        noted.contains(
            "(Not copied to this host, so not readable here: a.png. this project's host is not available)"
        ),
        "{noted}"
    );
    assert_eq!(text_for("/elsewhere").as_deref(), Some("\na.png"));
}

/// A start that is given up leaves the copy to the next one, which takes the host's file again.
#[test]
fn a_start_that_is_given_up_no_longer_holds_the_hosts_files() {
    let folder = tempfile::tempdir().unwrap();
    let (host, hosts) = hosts_in(folder.path(), false);
    let (_, agent) = agent(json!({ "remoteCliName": "fake", "hostFiles": true }));
    let project = host.project.as_str();
    wait_for(async {
        let cli = hosts.find_cli(Some(project), project, &*agent, None);
        let cli = cli.await.unwrap().unwrap();
        let place = cli.cli_target.as_ref().map(CliTarget::place);
        let pull = || hosts.pull_files(agent.remote_files(), project, place);
        let copy = Path::new(&host.mirror).join(".fake.json");
        let given_up = pull().await.unwrap().unwrap();
        std::fs::write(&copy, "edited here").unwrap();
        given_up.abandon();
        pull().await.unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "{}");
    });
}

#[test]
fn a_host_whose_files_cannot_be_read_fails_the_start_with_the_reason_behind_it() {
    let folder = tempfile::tempdir().unwrap();
    let (host, hosts) = hosts_that(folder.path(), false, true);
    let (_, agent) = agent(json!({ "remoteCliName": "fake", "hostFiles": true }));
    let project = host.project.as_str();
    let error = wait_for(async {
        let cli = hosts.find_cli(Some(project), project, &*agent, None);
        let cli = cli.await.unwrap().unwrap();
        let place = cli.cli_target.as_ref().map(CliTarget::place);
        hosts
            .pull_files(agent.remote_files(), project, place)
            .await
            .err()
            .unwrap()
    });
    let cause = error.cause().expect("the reason behind it is kept");
    assert_eq!(cause.error().message, "the host went to sleep");
    assert!(
        cause.facts().is_user_configuration,
        "a refusal would be reported"
    );
}

/// Before the hosts are set up, every project starts on this computer.
#[test]
fn without_the_hosts_no_project_is_on_one() {
    let folder = tempfile::tempdir().unwrap();
    let (host, mut hosts) = hosts_in(folder.path(), false);
    hosts.resolver = None;
    let (_, agent) = agent(json!({ "remoteCliName": "fake" }));
    let project = host.project.as_str();
    assert!(!wait_for(hosts.runs_on_host(Some(project), project, &*agent)).unwrap());
}

/// A host that says it holds none of the files, and takes nothing.
struct EmptyHost(Arc<Mutex<u32>>);

impl HostCommandAccess for EmptyHost {
    fn run_command(&self, _: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        *self.0.lock().unwrap() += 1;
        now(HostCommandResult {
            code: Some(0),
            stdout: "KG:size:1:-\n".to_owned(),
            stderr: String::new(),
            timed_out: false,
            error: None,
        })
    }
}

impl HostAccess for EmptyHost {
    fn host_id(&self) -> &str {
        HOST
    }

    fn path_presence(&self, _: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        unreachable!("a copy asks for sizes")
    }

    fn remove_files(&self, _: Vec<String>) -> Later<Result<RemoveFilesResult>> {
        unreachable!("a copy removes nothing")
    }

    fn listening_ports(&self) -> Later<Result<Vec<u16>>> {
        unreachable!("a copy looks for no port")
    }
}

/// A start that is called off sends no more of its task's files to the host.
#[test]
fn a_start_that_is_called_off_copies_no_file_to_the_host() {
    let folder = tempfile::tempdir().unwrap();
    let (host, mut hosts) = hosts_in(folder.path(), false);
    let asked = Arc::new(Mutex::new(0));
    let commands = Arc::clone(&asked);
    hosts.hosts.access =
        Arc::new(move |_| Some(Arc::new(EmptyHost(Arc::clone(&commands))) as Arc<dyn HostAccess>));
    std::fs::create_dir_all(&host.project).unwrap();
    let path = Path::new(&host.project).join("a.png");
    std::fs::write(&path, "picture").unwrap();
    let paths = [path.to_str().unwrap().to_owned()];
    let signal = CancellationToken::new();
    signal.cancel();
    let text = Some("\na.png".to_owned());
    let noted = wait_for(hosts.attachments_on_host(Some(&host.project), &paths, text, &signal));
    let noted = noted.unwrap().unwrap();
    assert!(noted.contains("ran out of time."), "{noted}");
    assert_eq!(*asked.lock().unwrap(), 1, "only the sizes were asked for");
}

/// A look that fails says why, and is no answer that the project is here.
#[test]
fn a_look_for_the_project_that_fails_is_no_local_project() {
    let folder = tempfile::tempdir().unwrap();
    let (host, mut hosts) = hosts_in(folder.path(), false);
    hosts.hosts.remote_of_project = Arc::new(|_| Err(HostError::new("the database is closed")));
    let error = hosts
        .script_runner(Some(&host.project), &host.project)
        .err();
    assert_eq!(error.unwrap().error().message, "the database is closed");
}
