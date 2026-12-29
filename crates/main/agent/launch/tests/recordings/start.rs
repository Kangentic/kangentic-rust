//! How a CLI is started, and what a launch waits for.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::hooks::*;
use kangentic_agent_launch::launch::*;
use kangentic_shared_types::{PermissionMode, ResolvedExecutionTarget, SessionIdCreation};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{Notify, oneshot};

use crate::each_case;
use crate::fake_disk::FakeDisk;
use crate::outside::{failed, logged, printed, programs};

const WINDOWS: Platform = Platform::Windows;

fn platform(name: &str) -> Platform {
    if name == "win32" {
        WINDOWS
    } else {
        Platform::Linux
    }
}

/// Waits for work that has a time limit.
fn finish<Work: Future>(work: Work) -> Work::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build();
    runtime.unwrap().block_on(work)
}

#[test]
fn names_the_other_scripts_of_a_cli() {
    each_case("shim-paths", |case| {
        let path: String = case.argument(0);
        let siblings = [".ps1", "", ".cmd", ".bat"].map(|ending| shim_sibling(&path, ending));
        let mut answer = siblings.to_vec();
        answer.push(shim_family_key(&path, WINDOWS));
        case.assert_returns(&answer);
    });
    each_case("shim-family-key-linux", |case| {
        case.assert_returns(&shim_family_key(
            &case.argument::<String>(0),
            Platform::Linux,
        ));
    });
}

#[test]
fn finds_the_script_that_starts_without_a_shell() {
    each_case("headless-cli-path", |case| {
        let disk = FakeDisk::default();
        for path in case.argument::<Vec<String>>(1) {
            disk.put(&path, "");
        }
        let platform = platform(&case.argument::<String>(2));
        case.assert_returns(&headless_cli_path(
            &disk,
            platform,
            &case.argument::<String>(0),
        ));
    });
}

#[test]
fn reads_an_execution_policy() {
    each_case("execution-policy", |case| {
        let policy = case.argument::<Option<String>>(0);
        case.assert_returns(&execution_policy_allows_scripts(policy.as_deref()));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Launch {
    agent_path: String,
    shell: Option<String>,
    prompt: Option<String>,
}

#[test]
fn starts_a_cli_that_npm_installed() {
    for (fixture, platform) in [
        ("shim-launches", WINDOWS),
        ("shim-launch-linux", Platform::Linux),
    ] {
        each_case(fixture, |case| {
            let disk = Arc::new(FakeDisk::of(case));
            let policies: BTreeMap<String, String> = case.argument(2);
            let (off_main, runs) = programs(platform, move |shell| match policies.get(shell) {
                Some(policy) => printed(policy),
                None => failed("not-started"),
            });
            let environment = || {
                let names = ["PSModulePath", "OF_APP"].map(str::to_owned);
                Environment::from_iter(names.map(|name| (name, "x".to_owned())))
            };
            let launcher = ShimLauncher::new(off_main, disk, Arc::new(environment), platform);
            let steps: Vec<Launch> = case.argument(0);
            let (launches, warnings) = logged(|| {
                finish(async {
                    let mut launches = Vec::new();
                    for step in &steps {
                        let (shell, prompt) = (step.shell.as_deref(), step.prompt.as_deref());
                        let launch = launcher.resolve(&step.agent_path, shell, prompt).await;
                        launches.push(without_missing_prompt(&launch));
                    }
                    launches
                })
            });
            let asked = runs.asked(|file, args, request| {
                let options = &request.options;
                let environment = options.env.as_ref().unwrap();
                assert!(environment.contains_key("OF_APP"));
                let mut names = environment.keys();
                let has_module_path = names.any(|name| name.eq_ignore_ascii_case("PSModulePath"));
                let timeout = options.timeout.unwrap().as_millis() as u64;
                json!([file, args, timeout, options.windows_hide, has_module_path])
            });
            case.assert_returns(
                &json!({ "launches": launches, "warnings": warnings, "asked": asked }),
            );
        });
    }
}

/// The recording has no key for a prompt that was not given.
fn without_missing_prompt(launch: &ShimLaunch) -> serde_json::Value {
    let mut launch = serde_json::to_value(launch).unwrap();
    let members = launch.as_object_mut().unwrap();
    members.retain(|_, member| !member.is_null());
    launch
}

#[test]
fn finds_git_for_windows() {
    each_case("git-for-windows", |case| {
        let environment: Environment = case.argument(0);
        let existing: Vec<String> = case.argument(1);
        let key = path_key_of(&environment);
        let folders = windows_path_folders(environment.get(key).map_or("", String::as_str));
        let exists = |path: &str| existing.iter().any(|found| found == path);
        let candidates = git_for_windows_bin_candidates(&environment, &folders, exists);
        case.assert_returns(&json!({ "key": key, "folders": folders, "candidates": candidates }));
    });
    each_case("append-path-folder", |case| {
        let (path, folder): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&append_path_folder(&path, &folder));
    });
}

#[test]
fn reads_what_the_login_shell_printed() {
    each_case("login-shell-node", |case| {
        case.assert_returns(&node_path_from_login_shell_output(
            &case.argument::<String>(0),
        ));
    });
}

#[test]
fn finds_the_node_of_the_profile() {
    each_case("hook-node", |case| {
        let environment: Environment = case.argument(0);
        let disk = FakeDisk::default();
        for path in case.argument::<Vec<String>>(1) {
            disk.put(&path, "");
        }
        let stdout: Option<String> = case.argument(2);
        let is_on_path: bool = case.argument(3);
        let platform = platform(&case.argument::<String>(4));
        let (off_main, runs) = programs(platform, move |_| match &stdout {
            Some(stdout) => printed(stdout),
            None => failed("timeout"),
        });
        let of_app = environment.clone();
        let hook_node = Arc::new(HookNode::new(
            off_main,
            Arc::new(disk),
            Arc::new(move |program| {
                let found = is_on_path.then(|| format!(r"C:\node\{program}.exe"));
                Box::pin(async { found.into_iter().collect() })
            }),
            Arc::new(move || of_app.clone()),
            platform,
        ));
        let read_environment = hook_node.read_environment();
        assert_eq!(read_environment(), environment);
        assert_eq!(hook_node.state(), HookNodeState::Unknown);
        let (state, lines) = logged(|| finish(hook_node.wait(LOGIN_SHELL_TIMEOUT)));
        let asked = runs.asked(|file, args, request| {
            assert_eq!(request.options.env.as_ref().unwrap()["TERM"], "dumb");
            let timeout = request.options.timeout.unwrap().as_millis() as u64;
            json!([file, args, timeout])
        });
        case.assert_returns(&json!({
            "state": state, "environment": read_environment(), "lines": lines, "asked": asked,
        }));
    });
}

/// The cases of `resolveHookNode` in the original's `hook-node.test.ts`.
#[tokio::test(start_paused = true)]
async fn looks_for_node_once() {
    let looks = Arc::new(AtomicUsize::new(0));
    let answer = Arc::new(Notify::new());
    let (counted, waits) = (Arc::clone(&looks), Arc::clone(&answer));
    let hook_node = Arc::new(HookNode::new(
        programs(WINDOWS, |_| failed("not-started")).0,
        Arc::new(FakeDisk::default()),
        Arc::new(move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
            let waits = Arc::clone(&waits);
            Box::pin(async move {
                waits.notified().await;
                vec!["node".to_owned()]
            })
        }),
        Arc::new(Environment::new),
        WINDOWS,
    ));
    hook_node.start();
    assert_eq!(hook_node.state(), HookNodeState::Unknown);
    let started = tokio::time::Instant::now();
    let wait = Duration::from_secs(3);
    assert_eq!(hook_node.wait(wait).await, HookNodeState::Unknown);
    assert_eq!(started.elapsed(), wait);
    answer.notify_one();
    assert_eq!(hook_node.wait(wait).await, HookNodeState::Yes);
    assert_eq!(started.elapsed(), wait);
    assert_eq!(hook_node.wait(wait).await, HookNodeState::Yes);
    assert_eq!(looks.load(Ordering::Relaxed), 1);
}

/// The CLI that is read, and what takes its answer.
type Read = (String, Option<oneshot::Sender<Result<(), ()>>>);

/// Reads of a CLI that answer when the test says so.
#[derive(Default)]
struct Discovery(Mutex<Vec<Read>>);

impl Discovery {
    fn read(&self, cli_path: &str) -> impl Future<Output = Result<(), ()>> + Send + use<> {
        let (answer, answered) = oneshot::channel();
        self.0
            .lock()
            .unwrap()
            .push((cli_path.to_owned(), Some(answer)));
        async { answered.await.unwrap_or(Err(())) }
    }

    fn answer_last(&self, answer: Result<(), ()>) {
        let last = self.0.lock().unwrap().last_mut().unwrap().1.take();
        last.unwrap().send(answer).unwrap();
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

/// The cases of the original's `discovery-warmup.test.ts`.
#[tokio::test(start_paused = true)]
async fn waits_for_what_a_cli_can_do() {
    let (warmup, discovery) = (DiscoveryWarmup::new(), Arc::new(Discovery::default()));
    let cli = ["/bin/agent".to_owned()];
    let started = tokio::time::Instant::now();
    let settle = |paths: &'static [&'static str]| {
        let paths: Vec<String> = paths.iter().map(|&path| path.to_owned()).collect();
        let (warmup, discovery) = (&warmup, &discovery);
        async move {
            warmup
                .settle(&paths, |path| discovery.read(path), SPAWN_DISCOVERY_SETTLE)
                .await
        }
    };
    settle(&[]).await;
    assert_eq!(discovery.count(), 0);

    // It lets the launch go at the bound, and the read runs on.
    settle(&["/bin/agent"]).await;
    assert_eq!(started.elapsed(), Duration::from_secs(8));

    // Two launches wait for the one read.
    let answer = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        discovery.answer_last(Ok(()));
    };
    tokio::join!(settle(&["/bin/agent"]), settle(&["/bin/agent"]), answer);
    assert_eq!(
        started.elapsed(),
        SPAWN_DISCOVERY_SETTLE + Duration::from_secs(1)
    );
    settle(&["/bin/agent"]).await;
    assert_eq!(
        started.elapsed(),
        SPAWN_DISCOVERY_SETTLE + Duration::from_secs(1)
    );
    assert_eq!(discovery.count(), 1);

    // The path of the CLI changed. A read that fails is made again.
    warmup.reset();
    for (answer, count) in [(Err(()), 2), (Ok(()), 3), (Ok(()), 3)] {
        let answered = async {
            tokio::task::yield_now().await;
            if discovery.count() == count && discovery.0.lock().unwrap()[count - 1].1.is_some() {
                discovery.answer_last(answer);
            }
        };
        tokio::join!(settle(&["/bin/agent"]), answered);
        assert_eq!(discovery.count(), count);
    }
    assert_eq!(discovery.0.lock().unwrap()[0].0, cli[0]);
}

type Creation = Result<SessionIdCreation, &'static str>;

#[derive(Default)]
struct Agent {
    takes_an_id: bool,
    cannot_create: bool,
    reports: bool,
    /// What the CLI answers. Without it the CLI never does.
    answer: Mutex<Option<oneshot::Receiver<Creation>>>,
    asked: Mutex<Vec<CreateSessionRequest>>,
    launches: Mutex<Vec<FreshLaunch>>,
    abandoned: Mutex<Vec<(String, String)>>,
}

impl FreshSessionAgent for Agent {
    type Failure = &'static str;

    fn supports_caller_session_id(&self) -> bool {
        self.takes_an_id
    }

    fn can_create_session_id(&self) -> bool {
        !self.cannot_create
    }

    fn reports_launch_session_id(&self, launch: &FreshLaunch) -> bool {
        self.launches.lock().unwrap().push(launch.clone());
        self.reports
    }

    fn create_session_id(&self, request: CreateSessionRequest) -> SessionIdRead<&'static str> {
        self.asked.lock().unwrap().push(request);
        let answer = self.answer.lock().unwrap().take();
        Box::pin(async move {
            match answer {
                Some(answer) => answer.await.unwrap_or(Err("gone")),
                None => std::future::pending().await,
            }
        })
    }

    fn abandon_fresh_session(&self, session_id: &str, server: &ResolvedExecutionTarget) {
        let abandoned = (session_id.to_owned(), server.url.clone());
        self.abandoned.lock().unwrap().push(abandoned);
    }
}

fn that_answers(answer: Creation) -> Arc<Agent> {
    let (sender, receiver) = oneshot::channel();
    sender.send(answer).unwrap();
    Arc::new(Agent {
        answer: Mutex::new(Some(receiver)),
        ..Agent::default()
    })
}

fn created(id: &str) -> Creation {
    Ok(SessionIdCreation::Ok {
        agent_session_id: id.to_owned(),
    })
}

fn launch() -> FreshLaunch {
    FreshLaunch {
        permission_mode: PermissionMode::Auto,
        non_interactive: Some(false),
        prompt: Some("Fix it".to_owned()),
    }
}

fn server() -> ResolvedExecutionTarget {
    let server = json!({
        "url": "http://server.test:4096", "workingDirectory": "/srv/work",
        "auth": { "kind": "basic", "username": "", "password": "secret" },
    });
    serde_json::from_value(server).unwrap()
}

/// The id, and how it came to be.
async fn resolve(
    agent: &Arc<Agent>,
    server: Option<&ResolvedExecutionTarget>,
    aborted: impl Future<Output = ()> + Send,
) -> (Option<String>, String) {
    let answer = resolve_fresh_agent_session_id(
        agent,
        &launch(),
        "/bin/agent",
        "/work",
        None,
        server,
        aborted,
    )
    .await;
    let outcome = answer.session_id_creation.as_str().to_owned();
    (answer.agent_session_id, outcome)
}

fn no_id(outcome: &str) -> (Option<String>, String) {
    (None, outcome.to_owned())
}

/// The cases of the original's `fresh-agent-session-id.test.ts`.
#[tokio::test]
async fn names_a_new_conversation() {
    let never = std::future::pending;
    let takes_an_id = Arc::new(Agent {
        takes_an_id: true,
        ..Agent::default()
    });
    let (id, outcome) = resolve(&takes_an_id, None, never()).await;
    assert!(
        id.is_some_and(|id| uuid::Uuid::parse_str(&id).is_ok_and(|id| id.get_version_num() == 4))
    );
    assert_eq!(outcome, "not_asked");
    assert!(takes_an_id.asked.lock().unwrap().is_empty());

    let creates = that_answers(created("chat-created"));
    let made = (Some("chat-created".to_owned()), "ok".to_owned());
    assert_eq!(resolve(&creates, None, never()).await, made);
    let asked = creates.asked.lock().unwrap().remove(0);
    assert_eq!(
        (&*asked.cli_path, &*asked.working_directory),
        ("/bin/agent", "/work")
    );
    assert_eq!(asked.server, None);

    let reports = Arc::new(Agent {
        reports: true,
        ..Agent::default()
    });
    assert_eq!(resolve(&reports, None, never()).await, no_id("not_asked"));
    assert_eq!(*reports.launches.lock().unwrap(), [launch()]);
    assert!(reports.asked.lock().unwrap().is_empty());

    let cannot = Arc::new(Agent {
        cannot_create: true,
        ..Agent::default()
    });
    assert_eq!(resolve(&cannot, None, never()).await, no_id("not_asked"));

    let none = [
        (
            Ok(SessionIdCreation::Failed {
                agent_session_id: (),
            }),
            "failed",
        ),
        (
            Ok(SessionIdCreation::Timeout {
                agent_session_id: (),
            }),
            "timeout",
        ),
        (
            Ok(SessionIdCreation::NoId {
                agent_session_id: (),
            }),
            "no_id",
        ),
        (Err("EACCES"), "failed"),
    ];
    for (answer, outcome) in none {
        assert_eq!(
            resolve(&that_answers(answer), None, never()).await,
            no_id(outcome)
        );
    }
}

#[tokio::test]
async fn stops_waiting_for_a_launch_that_was_called_off() {
    let called_off = that_answers(created("chat"));
    assert_eq!(resolve(&called_off, None, async {}).await, no_id("aborted"));
    assert!(called_off.asked.lock().unwrap().is_empty());

    // The CLI answers late. Only a conversation on a server has a turn running.
    for (target, late, abandoned) in [
        (Some(server()), "ses_late", 1),
        (Some(server()), "", 0),
        (None, "ses_late", 0),
    ] {
        let (answer, receiver) = oneshot::channel();
        let agent = Arc::new(Agent {
            answer: Mutex::new(Some(receiver)),
            ..Agent::default()
        });
        let aborted = tokio::task::yield_now();
        assert_eq!(
            resolve(&agent, target.as_ref(), aborted).await,
            no_id("aborted")
        );
        let asked = agent.asked.lock().unwrap().remove(0);
        assert_eq!(asked.server, target.map(|target| (target, launch())));
        assert!(agent.abandoned.lock().unwrap().is_empty());
        answer.send(created(late)).unwrap();
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        let expected = ("ses_late".to_owned(), "http://server.test:4096".to_owned());
        assert_eq!(*agent.abandoned.lock().unwrap(), vec![expected; abandoned]);
    }
}
