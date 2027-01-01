//! The cases of `tests/unit/design-serve.test.ts` for `designServeDepsFrom`, and what it hands on.

use std::sync::Mutex;

use tokio::net::TcpListener;

use super::*;
use crate::build_key_of;
use crate::error::PlainError;
use crate::test_support::{Reports, Repository, fake_git, real_git};

const PROJECT: &str = "project-1";
const PROJECT_PATH: &str = "/projects/app";
const TASK: &str = "task-1";
/// The host of a project while the projects cannot be read.
const UNREADABLE: &str = "unreadable";

struct FakeApp {
    project_path: Option<&'static str>,
    serve: Option<BoardServeConfig>,
    task: Option<ServedTask>,
    is_remote: bool,
    held: Vec<u16>,
    host: Option<&'static str>,
    host_ports: Option<Result<Vec<u16>, ()>>,
    shell_remote: Option<SpawnRemote>,
    asked: Mutex<Vec<String>>,
    requests: Mutex<Vec<DevPortRequest>>,
    on_exit: Mutex<Option<ExitListener>>,
    on_data_tap: Mutex<Option<DataTapListener>>,
}

fn serve_config() -> BoardServeConfig {
    BoardServeConfig {
        command: "npm run serve".to_owned(),
        url: "http://127.0.0.1:{{port}}/".to_owned(),
    }
}

fn task_in(lane_role: Option<SwimlaneRole>, worktree_path: Option<&str>) -> Option<ServedTask> {
    Some(ServedTask {
        swimlane_id: "lane-design".to_owned(),
        worktree_path: worktree_path.map(str::to_owned),
        lane_role,
    })
}

impl Default for FakeApp {
    fn default() -> Self {
        Self {
            project_path: Some(PROJECT_PATH),
            serve: Some(serve_config()),
            task: task_in(None, None),
            is_remote: false,
            held: Vec::new(),
            host: None,
            host_ports: None,
            shell_remote: None,
            asked: Mutex::default(),
            requests: Mutex::default(),
            on_exit: Mutex::default(),
            on_data_tap: Mutex::default(),
        }
    }
}

impl FakeApp {
    fn note(&self, what: String) {
        self.asked.lock().unwrap().push(what);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

struct FakeHost(Result<Vec<u16>, ()>);

impl HostPorts for FakeHost {
    fn listening_ports(&self) -> Answer<'_, Vec<u16>> {
        let ports = self.0.clone();
        Box::pin(async {
            ports.map_err(|()| Arc::new(PlainError::new("the host is away")) as Cause)
        })
    }
}

impl DesignServeApp for FakeApp {
    fn serve_for_path(&self, project_path: &str) -> Result<Option<BoardServeConfig>, Cause> {
        assert_eq!(project_path, PROJECT_PATH);
        Ok(self.serve.clone())
    }

    fn project_path_of(&self, project_id: &str) -> Result<Option<String>, Cause> {
        assert_eq!(project_id, PROJECT);
        Ok(self.project_path.map(str::to_owned))
    }

    fn task_of(&self, _project_id: &str, task_id: &str) -> Result<Option<ServedTask>, Cause> {
        assert_eq!(task_id, TASK);
        Ok(self.task.clone())
    }

    fn is_remote_project(&self, _project_id: &str) -> Result<bool, Cause> {
        Ok(self.is_remote)
    }

    fn dev_server_config(&self, project_path: Option<&str>) -> Result<AppConfigDevServer, Cause> {
        assert_eq!(project_path, self.project_path);
        Ok(AppConfigDevServer {
            port_range_start: Some(7000.into()),
            port_range_end: Some(7100.into()),
        })
    }

    fn dev_ports_for_task(&self, ledger_key: &str) -> Vec<u16> {
        self.note(format!("held by {ledger_key}"));
        self.held.clone()
    }

    fn reserve_dev_ports(&self, request: DevPortRequest) -> Answer<'_, Vec<u16>> {
        self.requests.lock().unwrap().push(request);
        let mut ports = self.held.clone();
        ports.push(7001);
        Box::pin(async { Ok(ports) })
    }

    fn release_dev_port_for_task(&self, ledger_key: &str) {
        self.note(format!("release {ledger_key}"));
    }

    fn host_of_project(&self, _project_id: &str) -> Result<Option<String>, Cause> {
        match self.host {
            Some(UNREADABLE) => Err(Arc::new(PlainError::new("the projects cannot be read"))),
            host => Ok(host.map(str::to_owned)),
        }
    }

    fn sync_port_forwards(&self) -> Answer<'_, ()> {
        self.note("sync forwards".to_owned());
        Box::pin(async { Ok(()) })
    }

    fn host_access_for(&self, host_id: &str) -> Option<Arc<dyn HostPorts>> {
        assert_eq!(Some(host_id), self.host);
        let ports = self.host_ports.clone()?;
        Some(Arc::new(FakeHost(ports)))
    }

    fn resolve_shell_remote<'a>(
        &'a self,
        _project_path: &'a str,
        _cwd: &'a str,
    ) -> Answer<'a, Option<SpawnRemote>> {
        Box::pin(async { Ok(self.shell_remote.clone()) })
    }

    fn shell(&self) -> Answer<'_, String> {
        Box::pin(async { Ok("pwsh".to_owned()) })
    }

    fn spawn_session(&self, input: SpawnSessionInput) -> Answer<'_, ()> {
        self.note(format!("spawn {}", input.command));
        Box::pin(async { Ok(()) })
    }

    fn subscribe_data_tap(&self, session_id: &str) -> ReleaseOutput {
        self.note(format!("listen to {session_id}"));
        Box::new(|| {})
    }

    fn end_shell_pane<'a>(&'a self, session_id: &'a str) -> Answer<'a, ()> {
        self.note(format!("end {session_id}"));
        Box::pin(async { Ok(()) })
    }

    fn close_design_browser_on_server(&self, task_id: &str, served_url: &str) {
        self.note(format!("close {task_id} {served_url}"));
    }

    fn on_exit(&self, listener: ExitListener) {
        *self.on_exit.lock().unwrap() = Some(listener);
    }

    fn on_data_tap(&self, listener: DataTapListener) {
        *self.on_data_tap.lock().unwrap() = Some(listener);
    }
}

fn deps_of(app: FakeApp) -> (AppDeps, Arc<FakeApp>) {
    let app = Arc::new(app);
    (
        AppDeps::new(
            fake_git().git,
            Arc::clone(&app) as _,
            Arc::new(SystemConnector),
        ),
        app,
    )
}

fn target_with(app: FakeApp) -> Option<ServeTarget> {
    deps_of(app).0.target(PROJECT, TASK).unwrap()
}

#[test]
fn gives_a_target_for_a_task_in_a_working_column() {
    let expected = ServeTarget {
        project_id: PROJECT.to_owned(),
        project_path: PROJECT_PATH.to_owned(),
        task_id: TASK.to_owned(),
        swimlane_id: "lane-design".to_owned(),
        cwd: PROJECT_PATH.to_owned(),
        serve: serve_config(),
    };
    assert_eq!(target_with(FakeApp::default()), Some(expected));
    let without = [
        FakeApp {
            task: task_in(Some(SwimlaneRole::Todo), None),
            ..FakeApp::default()
        },
        FakeApp {
            task: task_in(Some(SwimlaneRole::Done), None),
            ..FakeApp::default()
        },
        FakeApp {
            task: None,
            ..FakeApp::default()
        },
        FakeApp {
            serve: None,
            ..FakeApp::default()
        },
        FakeApp {
            project_path: None,
            ..FakeApp::default()
        },
    ];
    for app in without {
        assert_eq!(target_with(app), None);
    }
}

#[test]
fn runs_in_the_worktree_when_it_is_there() {
    let repository = Repository::new();
    let here = repository.path();
    let gone = repository.at("gone");
    let cwd = |worktree_path: &str, is_remote: bool| {
        let app = FakeApp {
            task: task_in(None, Some(worktree_path)),
            is_remote,
            ..FakeApp::default()
        };
        let deps = AppDeps::new(real_git(), Arc::new(app), Arc::new(SystemConnector));
        deps.target(PROJECT, TASK).unwrap().unwrap().cwd
    };
    assert_eq!(cwd(&here, false), here);
    assert_eq!(cwd(&gone, false), PROJECT_PATH);
    assert_eq!(cwd("", false), PROJECT_PATH);
    // Only the other computer knows whether a worktree of its own is there.
    assert_eq!(cwd(&gone, true), gone);
}

#[tokio::test]
async fn reserves_the_port_under_a_key_that_is_not_the_tasks() {
    let (deps, app) = deps_of(FakeApp::default());
    assert_eq!(deps.reserve_port(PROJECT, TASK).await.unwrap(), Some(7001));
    deps.release_port(TASK).await;
    assert_eq!(
        app.asked(),
        ["held by design-serve:task-1", "release design-serve:task-1"]
    );
    let request = DevPortRequest {
        project_id: PROJECT.to_owned(),
        ledger_key: "design-serve:task-1".to_owned(),
        count: 1,
        range: app.dev_server_config(Some(PROJECT_PATH)).unwrap(),
        taken_on_host: None,
    };
    assert_eq!(*app.requests.lock().unwrap(), [request]);
}

#[tokio::test]
async fn asks_for_one_port_more_than_it_holds() {
    let (deps, app) = deps_of(FakeApp {
        held: vec![7005],
        ..FakeApp::default()
    });
    assert_eq!(deps.reserve_port(PROJECT, TASK).await.unwrap(), Some(7001));
    assert_eq!(app.requests.lock().unwrap()[0].count, 2);

    let (deps, _) = deps_of(FakeApp {
        held: vec![7001],
        ..FakeApp::default()
    });
    assert_eq!(deps.reserve_port(PROJECT, TASK).await.unwrap(), None);
}

#[tokio::test]
async fn takes_no_port_the_other_computer_uses() {
    let on_host = |host_ports| FakeApp {
        host: Some("host"),
        host_ports,
        ..FakeApp::default()
    };
    let (deps, app) = deps_of(on_host(Some(Ok(vec![7000, 9000]))));
    assert_eq!(deps.reserve_port(PROJECT, TASK).await.unwrap(), Some(7001));
    let taken = app.requests.lock().unwrap()[0].taken_on_host.clone();
    assert_eq!(taken, Some(HashSet::from([7000, 9000])));
    assert_eq!(
        app.asked(),
        ["held by design-serve:task-1", "sync forwards"]
    );

    let (deps, _) = deps_of(on_host(None));
    assert_eq!(deps.reserve_port(PROJECT, TASK).await.unwrap(), None);
    let (deps, _) = deps_of(on_host(Some(Err(()))));
    assert!(deps.reserve_port(PROJECT, TASK).await.is_err());
}

#[tokio::test]
async fn a_project_whose_host_cannot_be_read_is_not_one_of_this_computer() {
    let (deps, app) = deps_of(FakeApp {
        host: Some(UNREADABLE),
        ..FakeApp::default()
    });
    assert!(deps.reserve_port(PROJECT, TASK).await.is_err());
    assert!(app.requests.lock().unwrap().is_empty());

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    assert!(deps.is_listening(PROJECT, port).await.is_err());
}

#[tokio::test]
async fn reads_the_build_of_a_real_worktree() {
    let repository = Repository::new();
    repository.write("app.txt", b"one\n");
    repository.commit("first");
    let deps = AppDeps::new(
        real_git(),
        Arc::new(FakeApp::default()),
        Arc::new(SystemConnector),
    );
    let clean = deps.read_build(&repository.path()).await.unwrap();
    let commit = repository.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let expected = WorktreeBuild {
        commit: commit.clone(),
        dirty: false,
        diff_hash: None,
    };
    assert_eq!(clean, expected);
    assert_eq!(build_key_of(&clean), commit[..7]);

    repository.write("app.txt", b"two\n");
    let changed = deps.read_build(&repository.path()).await.unwrap();
    let diff = repository.git(&["diff", "HEAD", "--no-ext-diff", "--no-color"]);
    assert!(changed.dirty);
    assert_eq!(changed.diff_hash, Some(diff_hash_of(&diff, &[])));

    repository.write("new.txt", b"new\n");
    let untracked = deps.read_build(&repository.path()).await.unwrap();
    assert_eq!(untracked.diff_hash, Some(diff_hash_of(&diff, &["new.txt"])));
    assert_ne!(untracked.diff_hash, changed.diff_hash);

    let folder = tempfile::tempdir().unwrap();
    let not_a_repository = folder.path().to_str().unwrap();
    let error = deps.read_build(not_a_repository).await.unwrap_err();
    assert!(
        error.to_string().contains("not a git repository"),
        "{error}"
    );
}

#[tokio::test]
async fn takes_the_other_computers_shell_for_a_project_there() {
    let (deps, _) = deps_of(FakeApp::default());
    let shell = deps.shell_for(PROJECT_PATH, "/w").await.unwrap();
    assert_eq!((shell.shell_name.as_str(), shell.remote), ("pwsh", None));

    let remote = SpawnRemote {
        host_id: "host".to_owned(),
        cwd: "/srv/app".to_owned(),
        shell_name: "zsh".to_owned(),
    };
    let (deps, _) = deps_of(FakeApp {
        shell_remote: Some(remote.clone()),
        ..FakeApp::default()
    });
    let shell = deps.shell_for(PROJECT_PATH, "/w").await.unwrap();
    assert_eq!(
        (shell.shell_name.as_str(), shell.remote),
        ("zsh", Some(remote))
    );
}

#[tokio::test]
async fn finds_a_server_on_either_loopback_address() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (deps, _) = deps_of(FakeApp::default());
    assert!(deps.is_listening(PROJECT, port).await.unwrap());
    // The other computer has to have it too, and has to say so.
    for (host_ports, listening) in [
        (Some(Ok(vec![port])), true),
        (Some(Ok(Vec::new())), false),
        (Some(Err(())), false),
        (None, false),
    ] {
        let (deps, _) = deps_of(FakeApp {
            host: Some("host"),
            host_ports,
            ..FakeApp::default()
        });
        assert_eq!(deps.is_listening(PROJECT, port).await.unwrap(), listening);
    }
    drop(listener);
    // On Linux a program that another test starts just now holds a copy of the socket until it runs.
    let closed = async {
        while deps.is_listening(PROJECT, port).await.unwrap() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), closed)
        .await
        .unwrap();

    // A computer may have no IPv6.
    if let Ok(listener) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await {
        let port = listener.local_addr().unwrap().port();
        assert!(deps.is_listening(PROJECT, port).await.unwrap());
    }
}

/// Listens on the addresses it holds, and notes the ones it was asked for.
struct FakeConnector(Vec<SocketAddr>, Mutex<Vec<(SocketAddr, Duration)>>);

impl Connector for FakeConnector {
    fn connects(&self, address: SocketAddr, timeout: Duration) -> BoxFuture<'_, bool> {
        self.1.lock().unwrap().push((address, timeout));
        let listens = self.0.contains(&address);
        Box::pin(async move { listens })
    }
}

#[tokio::test]
async fn tries_the_second_loopback_address_only_when_the_first_has_no_answer() {
    let first = SocketAddr::from((Ipv4Addr::LOCALHOST, 7123));
    let second = SocketAddr::from((Ipv6Addr::LOCALHOST, 7123));
    for (listening, asked) in [
        (vec![first, second], vec![first]),
        (vec![second], vec![first, second]),
        (Vec::new(), vec![first, second]),
    ] {
        let connector = Arc::new(FakeConnector(listening.clone(), Mutex::default()));
        let app = Arc::new(FakeApp::default());
        let deps = AppDeps::new(fake_git().git, app, Arc::clone(&connector) as _);
        let answer = deps.is_listening(PROJECT, 7123).await.unwrap();
        assert_eq!(answer, !listening.is_empty());
        let asked: Vec<_> = asked
            .into_iter()
            .map(|address| (address, Duration::from_secs(1)))
            .collect();
        assert_eq!(*connector.1.lock().unwrap(), asked);
    }
}

#[tokio::test]
async fn hands_the_rest_on_and_listens_to_the_sessions() {
    let app = Arc::new(FakeApp {
        host: Some("host"),
        host_ports: Some(Ok(Vec::new())),
        ..FakeApp::default()
    });
    let serves = DesignServes::new(Arc::new(Reports::default()));
    let as_app: Arc<dyn DesignServeApp> = Arc::clone(&app) as _;
    register_design_serve(&serves, &fake_git().git, &as_app);
    // The faked git gives no commit, so this start fails with no session.
    serves.ensure_design_serve(PROJECT, TASK).wait().await;
    let failure = serves.served_build_for(TASK).unwrap().failure.unwrap();
    assert!(
        failure
            .output_tail
            .starts_with("git could not read the worktree's commit: ")
    );
    app.on_data_tap.lock().unwrap().as_ref().unwrap()("no-session", "text\n");
    app.on_exit.lock().unwrap().as_ref().unwrap()("no-session", Some(1));
    assert_eq!(
        serves.served_build_for(TASK).unwrap().failure,
        Some(failure)
    );

    app.asked.lock().unwrap().clear();
    let deps = AppDeps::new(fake_git().git, as_app, Arc::new(SystemConnector));
    deps.close_browser(TASK, "http://127.0.0.1:7123/demo/");
    drop(deps.subscribe_output("serve-1"));
    deps.end_session("serve-1").await.unwrap();
    let expected = [
        "close task-1 http://127.0.0.1:7123/demo/",
        "listen to serve-1",
        "end serve-1",
    ];
    assert_eq!(app.asked(), expected);
}

#[tokio::test(start_paused = true)]
async fn starts_the_command_in_a_session_of_the_app_and_waits_between_two_looks() {
    let (deps, app) = deps_of(FakeApp::default());
    let target = deps.target(PROJECT, TASK).unwrap().unwrap();
    let input = crate::serve_spawn_input("session-1", &target, "npm run serve", None);
    deps.spawn(input).await.unwrap();
    assert_eq!(app.asked(), ["spawn npm run serve"]);

    let before = tokio::time::Instant::now();
    deps.sleep(Duration::from_secs(1)).await;
    assert_eq!(before.elapsed(), Duration::from_secs(1));
}
