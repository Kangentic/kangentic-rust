use super::*;
use crate::files::host_files::HostFiles;
use crate::files::host_transfer::{HostAccess, HostCommandAccess, ServiceAccess};
use crate::git::remote_board_config::RemoteTeamFileHost;
use crate::sessions::remote_session_relay::RemoteSessionFiles;
use kangentic_port_fixtures::load;
use kangentic_remote_link::error::{RemoteError, YesNo};
use kangentic_remote_link::link::host_installer::HostArch;
use kangentic_remote_link::link::host_request_unanswered::{
    HOST_REQUEST_UNANSWERED_ERROR_NAME, host_request_wait_of,
};
use serde::Deserialize;
use serde_json::Map;
use std::collections::VecDeque;
use std::path::PathBuf;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::testing::{advance, describe_error, settle};

#[test]
fn builds_the_arguments_of_ssh() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "ssh-args") {
        let key_path: Option<String> = case.argument(1);
        case.assert_result(&ssh_args_for(
            &case.argument::<String>(0),
            key_path.as_deref(),
        ));
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct HostSetting {
    name: Option<String>,
    destination: Option<String>,
    key_path: Option<String>,
    removed_at: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Setting {
    hosts: Option<HashMap<String, HostSetting>>,
    assets: Option<usize>,
    sessions: HashMap<String, Vec<RemoteSessionRoute>>,
    #[serde(deserialize_with = "present")]
    prompt: Option<Option<String>>,
    prompt_fails: bool,
    /// Set to remove each host as its live sessions are asked for.
    #[serde(skip)]
    removed_meanwhile: Arc<std::sync::OnceLock<RemoteHostService>>,
    #[serde(skip)]
    rows_fail: Arc<std::sync::atomic::AtomicBool>,
}

fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    Connect {
        host: String,
        r#as: String,
    },
    Disconnect {
        host: String,
        r#as: String,
    },
    Installed {
        fails: Option<String>,
    },
    Answer {
        with: Option<Value>,
    },
    Refuse {
        name: Option<String>,
        message: String,
        #[serde(default)]
        unanswered: bool,
    },
    Link {
        host: String,
        state: String,
    },
    Call {
        r#as: String,
        method: String,
        args: Vec<Value>,
    },
    End {
        r#as: String,
        host: String,
        projects: HashSet<String>,
        timeout_ms: Option<u64>,
        poll_ms: Option<u64>,
        keep: Option<HashSet<String>>,
        only: Option<HashSet<String>>,
        /// Whether what was let go of is ended too.
        #[serde(default)]
        let_go: bool,
    },
    LetGo {
        ids: HashSet<String>,
    },
    Forget {
        host: String,
    },
    Look {
        host: String,
    },
    Advance {
        ms: u64,
    },
}

/// What waits for a step to end it.
type Held<T> = Arc<Mutex<VecDeque<oneshot::Sender<Result<T>>>>>;

fn hold<T: Send + 'static>(held: &Held<T>) -> Later<Result<T>> {
    let (sender, receiver) = oneshot::channel();
    lock(held).push_back(sender);
    Box::pin(async move { receiver.await.unwrap() })
}

fn finish<T>(held: &Held<T>, outcome: Result<T>) {
    if let Some(sender) = lock(held).pop_front() {
        let _ = sender.send(outcome);
    }
}

fn argument<T: DeserializeOwned>(args: &[Value], index: usize) -> T {
    serde_json::from_value(args.get(index).cloned().unwrap_or_default()).unwrap()
}

/// The method of the original by its name.
fn call(service: &RemoteHostService, method: &str, args: &[Value]) -> Later<Result<Value>> {
    fn shown<T: Serialize + 'static>(
        answer: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Later<Result<Value>> {
        Box::pin(async move { answer.await.map(|answer| json!(answer)) })
    }
    let host: String = argument(args, 0);
    let text = |index: usize| argument::<String>(args, index);
    let (service, id) = (service.clone(), host.as_str());
    match method {
        "hostInfo" => shown(async move { service.host_info(&host).await }),
        "resolveRemote" => {
            let path = text(1);
            shown(async move { service.resolve_remote(&host, &path).await })
        }
        "programInfo" => shown(async move { service.program_info(&host).await }),
        "writeFiles" => shown(service.write_files(id, argument(args, 1), argument(args, 2))),
        "writeFileRaw" => shown(service.write_file_raw(id, &text(1), &text(2), argument(args, 3))),
        "jsonPatch" => shown(service.json_patch(id, &argument(args, 1))),
        "watchHooks" => {
            let status_file: Option<String> = argument(args, 3);
            shown(service.watch_hooks(id, &text(1), &text(2), status_file.as_deref()))
        }
        "unwatchHooks" => shown(service.unwatch_hooks(id, &text(1))),
        "watchFiles" => {
            let searches: Option<Vec<HostFileSearch>> = argument(args, 3);
            shown(service.watch_files(
                id,
                &text(1),
                argument(args, 2),
                searches.unwrap_or_default(),
            ))
        }
        "unwatchFiles" => shown(service.unwatch_files(id, &text(1))),
        "removeFiles" => shown(service.remove_files(id, argument(args, 1), argument(args, 2))),
        "removeEmptyDirectories" => shown(service.remove_empty_directories(id, argument(args, 1))),
        "runCommand" => shown(service.run_command(id, argument(args, 1))),
        "listeningPorts" => shown(service.listening_ports(id)),
        "readFile" => shown(service.read_file(id, &text(1), argument(args, 2))),
        "pathPresence" => shown(service.path_presence(id, argument(args, 1))),
        "snapshot" => shown(service.snapshot(id)),
        "retireIfIdle" => shown(service.retire_if_idle(id, argument(args, 1))),
        "pruneVersions" => shown(service.prune_versions(id, argument(args, 1), argument(args, 2))),
        _ => panic!("no such method: {method}"),
    }
}

fn link_state(name: &str) -> RemoteLinkState {
    use RemoteLinkState::{Connected, Connecting, Reconnecting, Stopped};
    let states = [Connecting, Connected, Reconnecting, Stopped];
    states
        .into_iter()
        .find(|state| state.as_str() == name)
        .unwrap()
}

fn wait_of(error: &HostError) -> Value {
    let Some(wait) = host_request_wait_of(&error.error) else {
        return Value::Null;
    };
    let mut told = json!({ "method": wait.method, "waitedMs": wait.waited_ms as u64 });
    let members = [
        (
            "linkState",
            wait.link_state.map(HostRequestLinkState::as_str),
        ),
        ("hostGap", wait.host_gap.map(YesNo::as_str)),
        ("hostTookRequest", wait.host_took_request.map(YesNo::as_str)),
    ];
    for (key, value) in members {
        if let Some(value) = value {
            told[key] = value.into();
        }
    }
    told
}

struct Run {
    started: Instant,
    told: Arc<Mutex<Vec<Value>>>,
    answers: Arc<Mutex<Vec<Value>>>,
    installs: Held<InstalledHost>,
    requests: Held<Option<Value>>,
    service: RemoteHostService,
    /// What the app has let go of.
    let_go: Arc<Mutex<HashSet<String>>>,
}

fn at(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap()
}

impl Run {
    fn new(setting: Setting) -> Self {
        let started = Instant::now();
        let told: Arc<Mutex<Vec<Value>>> = Arc::default();
        let (installs, requests): (Held<InstalledHost>, Held<Option<Value>>) = Default::default();
        let tell = {
            let told = told.clone();
            move |key: &str, value: Value| {
                lock(&told).push(json!({ "at": at(started), key: value }))
            }
        };
        let hosts = setting
            .hosts
            .unwrap_or_else(|| HashMap::from([("a".to_owned(), HostSetting::default())]));
        let removed_meanwhile = setting.removed_meanwhile.clone();
        let rows_fail = setting.rows_fail.clone();
        let deps = RemoteHostServiceDeps {
            ssh_path: "ssh".to_owned(),
            hosts: Arc::new(move |id| {
                if rows_fail.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err(HostError::new("database is locked"));
                }
                let Some(host) = hosts.get(id).cloned() else {
                    return Ok(None);
                };
                Ok(Some(SshHost {
                    id: id.to_owned(),
                    name: host.name.unwrap_or_else(|| "Lab".to_owned()),
                    destination: host.destination.unwrap_or_else(|| "dev@lab".to_owned()),
                    key_path: host.key_path,
                    key_created: false,
                    created_at: String::new(),
                    removed_at: host.removed_at,
                    reveal_pending: false,
                }))
            }),
            send: {
                let (told, requests) = (told.clone(), requests.clone());
                Arc::new(move |mut request| {
                    let raw = match &mut request {
                        RemoteHostRequest::Helper { raw, .. } => raw.take(),
                        _ => None,
                    };
                    let mut entry = json!({ "at": at(started), "request": request });
                    if let Some(raw) = raw {
                        entry["raw"] = String::from_utf8(raw).unwrap().into();
                    }
                    lock(&told).push(entry);
                    hold(&requests)
                })
            },
            program: Arc::new(move || {
                let asset = HostAsset {
                    version: "1.0.0".to_owned(),
                    sha256: "a".to_owned(),
                    arch: HostArch::X64,
                    file_path: PathBuf::from("/x"),
                    prepare: None,
                };
                HostProgramRead {
                    assets: vec![asset; setting.assets.unwrap_or(1)],
                    problem: None,
                }
            }),
            install_id: "install-a".to_owned(),
            label: "a test computer".to_owned(),
            install: {
                let (tell, installs) = (tell.clone(), installs.clone());
                Arc::new(move |target, _| {
                    tell("install", json!(target.args));
                    hold(&installs)
                })
            },
            live_sessions: Arc::new(move |id| {
                if let Some(service) = removed_meanwhile.get() {
                    // It counts as removed before the call returns.
                    drop(service.disconnect(id));
                }
                setting.sessions.get(id).cloned().unwrap_or_default()
            }),
            capture_key_prompt: (setting.prompt.is_some() || setting.prompt_fails).then(
                || -> CaptureKeyPrompt {
                    let prompt = setting.prompt.flatten();
                    Arc::new(move |args| {
                        tell("prompt", json!(args));
                        Box::pin(ready(prompt.clone()))
                    })
                },
            ),
            clock: Arc::new(move || 1_000_000 + at(started)),
        };
        Self {
            started,
            told,
            answers: Arc::default(),
            installs,
            requests,
            service: RemoteHostService::new(deps),
            let_go: Arc::default(),
        }
    }

    fn watch(&self, name: String, work: impl Future<Output = Result<Value>> + Send + 'static) {
        let (answers, started) = (self.answers.clone(), self.started);
        tokio::spawn(async move {
            let outcome = work.await;
            let at = at(started);
            let entry = match outcome {
                Ok(result) => json!({ "at": at, "as": name, "result": result }),
                Err(error) => {
                    json!({ "at": at, "as": name, "error": describe_error(&error), "wait": wait_of(&error) })
                }
            };
            lock(&answers).push(entry);
        });
    }

    async fn step(&self, step: Step) {
        let service = &self.service;
        match step {
            Step::Connect { host, r#as } => {
                let connected = service.connect(&host);
                self.watch(r#as, async move { connected.await.map(|()| Value::Null) });
            }
            Step::Disconnect { host, r#as } => {
                let gone = service.disconnect(&host);
                self.watch(r#as, async move { gone.await.map(|()| Value::Null) });
            }
            Step::Installed { fails: None } => {
                let installed = InstalledHost {
                    directory: "/home/dev/.kangentic".to_owned(),
                    relay_command: "relay".to_owned(),
                    installed: true,
                };
                finish(&self.installs, Ok(installed));
            }
            Step::Installed {
                fails: Some(message),
            } => finish(&self.installs, Err(HostError::new(message))),
            Step::Answer { with } => finish(&self.requests, Ok(with)),
            Step::Refuse {
                name,
                message,
                unanswered,
            } => {
                let mut error = RemoteError::new(message);
                if unanswered {
                    error = RemoteError::named(HOST_REQUEST_UNANSWERED_ERROR_NAME, error.message)
                        .with_code("HOST_NO_ANSWER");
                    error.host_gap = Some(YesNo::Yes);
                }
                error.name = name.unwrap_or(error.name);
                finish(&self.requests, Err(error.into()));
            }
            Step::Link { host, state } => service.note_link_state(&host, link_state(&state)),
            Step::Call { r#as, method, args } => self.watch(r#as, call(service, &method, &args)),
            Step::End {
                r#as,
                host,
                projects,
                timeout_ms,
                poll_ms,
                keep,
                only,
                let_go,
            } => {
                let defaults = EndSessions::default();
                let options = EndSessions {
                    timeout: timeout_ms.map_or(defaults.timeout, Duration::from_millis),
                    poll: poll_ms.map_or(defaults.poll, Duration::from_millis),
                    keep: keep.unwrap_or_default(),
                    only,
                    let_go: let_go.then(|| -> Arc<dyn Fn() -> HashSet<String> + Send + Sync> {
                        let ids = self.let_go.clone();
                        Arc::new(move || lock(&ids).clone())
                    }),
                };
                let service = service.clone();
                self.watch(r#as, async move {
                    let ended = service
                        .end_sessions_left_running(&host, &projects, &options)
                        .await;
                    ended.map(|ended| json!(ended))
                });
            }
            Step::LetGo { ids } => *lock(&self.let_go) = ids,
            Step::Forget { host } => service.forget_program(&host),
            Step::Look { host } => {
                let version = service
                    .program_version(&host)
                    .map_or_else(|| json!("not said"), |version| json!(version));
                let supports = [HelperMethod::HostInfo, HelperMethod::RetireIfIdle]
                    .map(|method| service.supports(&host, method));
                lock(&self.told).push(json!({
                    "at": at(self.started), "connected": service.is_connected(&host), "all": service.connected_hosts(),
                    "link": service.link_state(&host).map(RemoteLinkState::as_str), "version": version, "supports": supports,
                }));
            }
            Step::Advance { ms } => advance(ms).await,
        }
        settle().await;
    }
}

#[tokio::test(start_paused = true)]
async fn asks_and_answers_as_the_original_does() {
    plays("host-service").await;
}

/// The app still holds such a terminal, as it does each one that a session works in.
#[tokio::test(start_paused = true)]
async fn ends_a_terminal_that_was_let_go_of_and_none_that_is_used() {
    plays("newer/host-service-let-go").await;
}

async fn plays(recording: &str) {
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let run = Run::new(case.argument(0));
        for step in case.argument::<Vec<Step>>(1) {
            run.step(step).await;
        }
        let shown = |entries: &Mutex<Vec<Value>>| Value::Array(lock(entries).clone());
        let result = Map::from_iter([
            ("told".to_owned(), shown(&run.told)),
            ("answers".to_owned(), shown(&run.answers)),
        ]);
        case.assert_returns(&result);
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_makes_no_sense_is_an_error() {
    let run = Run::new(Setting::default());
    let ports = tokio::spawn(run.service.listening_ports("a"));
    settle().await;
    finish(&run.requests, Ok(Some(json!({ "ports": "none" }))));
    let error = ports.await.unwrap().unwrap_err();
    assert!(
        error
            .message()
            .starts_with("The host's answer to listeningPorts makes no sense: ")
    );
}

/// Sends one call, lets the host refuse it, and gives what went to the link and the words that came back.
async fn sent<T: Send + 'static>(run: &Run, call: Later<Result<T>>) -> (Value, String) {
    let waiting = tokio::spawn(async move { call.await.map(drop) });
    settle().await;
    let mut told = lock(&run.told).pop().unwrap();
    told["at"] = Value::Null;
    finish(&run.requests, Err(HostError::new("the host said no")));
    let error = waiting.await.unwrap().unwrap_err();
    (told, error.message().to_owned())
}

/// The relay of a session, the team file and the setup of an agent each reach the service through a narrow way
/// of their own. Each has to ask the host what the service is asked, which the recording holds, and pass its
/// refusal on: a write or a removal that failed must not look done.
#[tokio::test(start_paused = true)]
async fn every_way_to_the_service_asks_the_host_the_same_thing() {
    let run = Run::new(Setting::default());
    let service = run.service.clone();
    let access = ServiceAccess {
        service: service.clone(),
        host_id: "a".to_owned(),
    };
    let paths = || vec!["/home/dev/a".to_owned(), "/home/dev/b".to_owned()];
    let expect = || IndexMap::from([("/home/dev/a".to_owned(), "as it was".to_owned())]);
    let file = || -> Vec<HostFileWrite> {
        serde_json::from_value(json!([{ "path": "/home/dev/a", "content": "text" }])).unwrap()
    };
    let watched = || -> Vec<WatchedFile> {
        serde_json::from_value(json!([{ "key": "status", "path": "/home/dev/s" }])).unwrap()
    };
    let searches = || -> Vec<HostFileSearch> {
        serde_json::from_value(json!([
            { "key": "log", "directory": "/home/dev/logs", "depth": 2, "fileName": "a" }
        ]))
        .unwrap()
    };
    let command = || -> HostCommandRequest {
        serde_json::from_value(json!({ "file": "git", "args": ["status"], "timeoutMs": 5000 }))
            .unwrap()
    };
    let patch = || -> JsonPatchRequest {
        serde_json::from_value(json!({ "path": "/home/dev/c.json", "ops": [] })).unwrap()
    };
    let folders = || Some(vec!["/home/dev/made".to_owned()]);

    // The session relay.
    let relay: &dyn RemoteSessionFiles = &service;
    let pairs = [
        (
            sent(&run, relay.write_files("a", file(), folders())).await,
            sent(&run, service.write_files("a", file(), folders())).await,
        ),
        (
            sent(
                &run,
                relay.write_file_raw("a", "/home/dev/key", "secret".to_owned(), 0o600),
            )
            .await,
            sent(
                &run,
                service.write_file_raw("a", "/home/dev/key", "secret", Some(0o600)),
            )
            .await,
        ),
        (
            sent(
                &run,
                relay.watch_hooks("a", "s1", "/home/dev/hooks", "/home/dev/st"),
            )
            .await,
            sent(
                &run,
                service.watch_hooks("a", "s1", "/home/dev/hooks", Some("/home/dev/st")),
            )
            .await,
        ),
        (
            sent(&run, relay.unwatch_hooks("a", "s1")).await,
            sent(&run, service.unwatch_hooks("a", "s1")).await,
        ),
        (
            sent(&run, relay.watch_files("a", "s1", watched(), searches())).await,
            sent(&run, service.watch_files("a", "s1", watched(), searches())).await,
        ),
        (
            sent(&run, relay.unwatch_files("a", "s1")).await,
            sent(&run, service.unwatch_files("a", "s1")).await,
        ),
        (
            sent(&run, relay.remove_files("a", paths(), Some(expect()))).await,
            sent(&run, service.remove_files("a", paths(), Some(expect()))).await,
        ),
        (
            sent(&run, relay.remove_empty_directories("a", paths())).await,
            sent(&run, service.remove_empty_directories("a", paths())).await,
        ),
        (
            sent(&run, relay.run_command("a", command())).await,
            sent(&run, service.run_command("a", command())).await,
        ),
        // The team's file.
        (
            sent(
                &run,
                RemoteTeamFileHost::read_file(&service, "a", "/home/dev/kangentic.json", 7),
            )
            .await,
            sent(
                &run,
                service.read_file("a", "/home/dev/kangentic.json", Some(7.0)),
            )
            .await,
        ),
        (
            sent(&run, RemoteTeamFileHost::write_files(&service, "a", file())).await,
            sent(&run, service.write_files("a", file(), None)).await,
        ),
        // The setup of an agent.
        (
            sent(&run, HostFiles::read_file(&access, "/home/dev/a")).await,
            sent(&run, service.read_file("a", "/home/dev/a", None)).await,
        ),
        (
            sent(&run, access.json_patch(&patch())).await,
            sent(&run, service.json_patch("a", &patch())).await,
        ),
        (
            sent(&run, HostFiles::write_files(&access, file())).await,
            sent(&run, service.write_files("a", file(), None)).await,
        ),
        (
            sent(&run, access.remove_files_as(paths(), Some(expect()))).await,
            sent(&run, service.remove_files("a", paths(), Some(expect()))).await,
        ),
        (
            sent(&run, access.presence_of(paths())).await,
            sent(&run, service.path_presence("a", paths())).await,
        ),
        // Files to and from a host.
        (
            sent(&run, access.run_command(command())).await,
            sent(&run, service.run_command("a", command())).await,
        ),
        (
            sent(&run, access.path_presence(paths())).await,
            sent(&run, service.path_presence("a", paths())).await,
        ),
        (
            sent(&run, access.remove_files(paths())).await,
            sent(&run, service.remove_files("a", paths(), None)).await,
        ),
        (
            sent(&run, access.listening_ports()).await,
            sent(&run, service.listening_ports("a")).await,
        ),
    ];
    for (through, direct) in pairs {
        assert_eq!(through, direct);
        assert_eq!(through.1, "the host said no", "{}", through.0);
    }
}

fn told_so_far(run: &Run) -> String {
    lock(&run.told).iter().map(Value::to_string).collect()
}

/// A link that starts after its host was removed would dial it for as long as the app runs.
#[tokio::test(start_paused = true)]
async fn a_host_removed_as_its_link_is_about_to_start_gets_none() {
    let setting = Setting::default();
    let removed_meanwhile = setting.removed_meanwhile.clone();
    let run = Run::new(setting);
    assert!(removed_meanwhile.set(run.service.clone()).is_ok());
    run.step(Step::Connect {
        host: "a".to_owned(),
        r#as: "connect".to_owned(),
    })
    .await;
    run.step(Step::Installed { fails: None }).await;
    let told = told_so_far(&run);
    assert!(told.contains("removeHost"), "{told}");
    assert!(!told.contains("addHost"), "{told}");
}

/// Somebody who removes a host and adds it again while something waits for it gets the new link.
#[tokio::test(start_paused = true)]
async fn a_request_waits_for_the_connect_that_replaced_the_one_it_waited_for() {
    for first_fails in [Some("the first install failed".to_owned()), None] {
        let run = Run::new(Setting::default());
        let host = || "a".to_owned();
        for step in [
            Step::Connect {
                host: host(),
                r#as: "first".to_owned(),
            },
            Step::Call {
                r#as: "ports".to_owned(),
                method: "listeningPorts".to_owned(),
                args: vec![json!("a")],
            },
            Step::Disconnect {
                host: host(),
                r#as: "gone".to_owned(),
            },
            Step::Connect {
                host: host(),
                r#as: "second".to_owned(),
            },
            Step::Installed {
                fails: first_fails.clone(),
            },
            Step::Installed { fails: None },
            // The removal, the new link, and then what was asked.
            Step::Answer { with: None },
            Step::Answer { with: None },
            Step::Answer {
                with: Some(json!({ "ports": [1] })),
            },
        ] {
            run.step(step).await;
        }
        let answers = lock(&run.answers).clone();
        let ports = answers.iter().find(|answer| answer["as"] == "ports");
        assert_eq!(
            ports.map(|answer| &answer["result"]),
            Some(&json!([1])),
            "{first_fails:?} {answers:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_lost_link_says_why_when_the_hosts_name_cannot_be_read() {
    let setting = Setting::default();
    let rows_fail = setting.rows_fail.clone();
    let run = Run::new(setting);
    run.step(Step::Call {
        r#as: "ports".to_owned(),
        method: "listeningPorts".to_owned(),
        args: vec![json!("a")],
    })
    .await;
    rows_fail.store(true, std::sync::atomic::Ordering::SeqCst);
    run.step(Step::Refuse {
        name: Some(HOST_UNREACHABLE_ERROR_NAME.to_owned()),
        message: "the link is down".to_owned(),
        unanswered: false,
    })
    .await;
    let answers = lock(&run.answers).clone();
    assert_eq!(answers[0]["error"]["message"], "database is locked");
}
