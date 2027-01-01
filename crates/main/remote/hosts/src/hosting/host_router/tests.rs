use super::*;
use bytes::Bytes;
use kangentic_port_fixtures::load;
use kangentic_remote_link::connection::{Connection, StreamEvent};
use kangentic_remote_link::link::PortListener;
use kangentic_remote_link::process::{ProgramStart, RunningProgram};
use kangentic_remote_link::protocol::messages::PortMessage;
use kangentic_remote_link::protocol::resume_endpoint::{
    EndpointLimits, EndpointOptions, Event, LinkStream, ProtocolRange, ResumeEndpoint, Role,
};
use serde::Deserialize;
use std::sync::Mutex;
use tokio::time::Instant;

use crate::error::HostError;
use crate::lock;
use crate::testing::{advance, describe_error, settle};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Setting {
    dial_fails: Option<String>,
    #[serde(default)]
    children: usize,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    Command {
        command: PtyCommand,
    },
    Request {
        r#as: String,
        method: String,
        params: Value,
        timeout_ms: Option<u64>,
    },
    Port {
        id: u64,
    },
    Quit,
    Look,
    Advance {
        ms: u64,
    },
}

#[derive(Clone)]
struct Told {
    started: Instant,
    entries: Arc<Mutex<Vec<Value>>>,
}

impl Told {
    fn tell(&self, key: &str, value: impl Into<Value>) {
        let at = u64::try_from(self.started.elapsed().as_millis()).unwrap();
        lock(&self.entries).push(json!({ "at": at, key: value.into() }));
    }
}

struct Core {
    told: Told,
    children: usize,
}

impl RoutedCore for Core {
    fn handle_command(&self, command: &PtyCommand) {
        self.told.tell("command", json!(command));
    }

    fn handle_request(&self, method: &str, params: Value) -> Later<Answer> {
        self.told.tell("request", json!([method, params]));
        Box::pin(std::future::ready(Ok(Some("from here".into()))))
    }

    fn attach_renderer_port(&self, renderer_id: u64, _port: &Arc<dyn RendererPort>) {
        self.told.tell("port", renderer_id);
    }

    fn note_remote_activity(&self, session_id: &str, activity: &str) {
        self.told.tell("activity", json!([session_id, activity]));
    }

    fn note_remote_session_ended(&self, session_id: &str) {
        self.told.tell("ended", session_id);
    }

    fn live_child_count(&self) -> usize {
        self.children
    }
}

struct Port;

impl RendererPort for Port {
    fn post_message(&self, _message: PortMessage) {}
    fn listen(&self, _listener: PortListener) {}
}

struct NoPrograms;

impl ProgramStarter for NoPrograms {
    fn start(&self, start: ProgramStart) -> Result<RunningProgram, RemoteError> {
        panic!("no port is forwarded: {start:?}")
    }
}

fn router(setting: &Setting, told: &Told) -> HostRouter {
    let (events, dials, lines) = (told.clone(), told.clone(), told.clone());
    let started = told.started;
    let dial_fails = setting.dial_fails.clone();
    HostRouter::new(HostRouterOptions {
        core: Arc::new(Core {
            told: told.clone(),
            children: setting.children,
        }),
        emit: Arc::new(move |event| events.tell("event", json!(event))),
        connect_to: Arc::new(move |connection| {
            dials.tell("dials", json!(connection));
            let dial_fails = dial_fails.clone();
            Arc::new(move || match dial_fails.clone() {
                Some(message) => Box::pin(std::future::ready(Err(RemoteError::new(message)))),
                None => Box::pin(std::future::pending()),
            })
        }),
        log: Arc::new(move |line| lines.tell("log", line)),
        report_handled: Arc::new(|code, error| panic!("{code}: {error}")),
        reconnect: Reconnect {
            initial_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(400),
        },
        clock: Arc::new(move || 1_000_000 + u64::try_from(started.elapsed().as_millis()).unwrap()),
        programs: Arc::new(NoPrograms),
        env: Arc::new(Default::default),
    })
}

#[tokio::test(start_paused = true)]
async fn sends_each_message_where_the_original_does() {
    let recorded = ["host-router", "newer/host-router-removed"];
    let cases = recorded.map(|name| load(env!("CARGO_MANIFEST_DIR"), name));
    for case in cases.into_iter().flatten() {
        let setting: Setting = case.argument(0);
        let told = Told {
            started: Instant::now(),
            entries: Arc::default(),
        };
        let answers = Told {
            started: told.started,
            entries: Arc::default(),
        };
        let router = router(&setting, &told);
        for step in case.argument::<Vec<Step>>(1) {
            match step {
                Step::Command { command } => router.handle_command(&command).unwrap(),
                Step::Request {
                    r#as,
                    method,
                    params,
                    timeout_ms,
                } => {
                    let answer = router.handle_request(
                        &method,
                        params,
                        timeout_ms.map(Duration::from_millis),
                    );
                    let told = answers.clone();
                    tokio::spawn(async move {
                        match answer.await {
                            Ok(answer) => told.tell("answer", json!([r#as, answer])),
                            Err(error) => {
                                told.tell(
                                    "refused",
                                    json!([r#as, describe_error(&HostError::from(error))]),
                                );
                            }
                        }
                    });
                }
                Step::Port { id } => {
                    router.attach_renderer_port(id, &(Arc::new(Port) as Arc<dyn RendererPort>))
                }
                Step::Quit => router.begin_shutdown(),
                Step::Look => {
                    let link = router.hub().link_of("host-a-long-name");
                    let state = link.map(|link| link.state().as_str());
                    let host = router.hub().host_of_session("s1");
                    told.tell("look", json!([router.live_child_count(), state, host]));
                }
                Step::Advance { ms } => advance(ms).await,
            }
            settle().await;
        }
        case.assert_returns(
            &json!({ "told": *lock(&told.entries), "answers": *lock(&answers.entries) }),
        );
    }
}

#[tokio::test]
async fn an_operation_it_does_not_know_is_refused() {
    let told = Told {
        started: Instant::now(),
        entries: Arc::default(),
    };
    let router = router(
        &Setting {
            dial_fails: None,
            children: 0,
        },
        &told,
    );
    let error = router
        .handle_request("remote", json!({ "op": "dance" }), None)
        .await
        .unwrap_err();
    assert!(error.message.starts_with("unknown remote operation: "));
}

/// Keeps what it was asked to start, and starts nothing.
#[derive(Default)]
struct Asked(Mutex<Vec<ProgramStart>>);

impl ProgramStarter for Asked {
    fn start(&self, start: ProgramStart) -> Result<RunningProgram, RemoteError> {
        lock(&self.0).push(start);
        Err(RemoteError::new("spawn ssh ENOENT"))
    }
}

#[tokio::test]
async fn a_host_is_dialed_with_its_own_ssh_and_its_own_command() {
    let programs = Arc::new(Asked::default());
    let connect_to = ssh_connection(programs.clone(), Arc::new(Default::default));
    let connect = connect_to(&RemoteHostConnection {
        ssh_path: "/usr/bin/ssh".to_owned(),
        args: vec![
            "-p".to_owned(),
            "2222".to_owned(),
            "dev@example.com".to_owned(),
        ],
        remote_command: "run-the-helper".to_owned(),
        install_id: "install-1".to_owned(),
        label: "desk".to_owned(),
    });
    assert!(lock(&programs.0).is_empty(), "nothing starts before a dial");
    let _stream = connect().await;
    let started = lock(&programs.0);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].program, "/usr/bin/ssh");
    assert!(started[0].args.iter().any(|arg| arg == "2222"));
    assert_eq!(started[0].args.last().unwrap(), "run-the-helper");
}

#[tokio::test(start_paused = true)]
async fn asks_no_host_it_does_not_have_for_its_ports_or_anything_else() {
    let told = Told {
        started: Instant::now(),
        entries: Arc::default(),
    };
    let setting = Setting {
        dial_fails: None,
        children: 0,
    };
    let router = router(&setting, &told);
    for asker in [Weak::new(), Arc::downgrade(&router.0)] {
        let error = listening_ports(asker, "nowhere".to_owned())
            .await
            .unwrap_err();
        assert_eq!(error.message, not_connected("nowhere").message);
    }
    let connection = json!({
        "sshPath": "ssh", "args": [], "remoteCommand": "helper", "installId": "i", "label": "l",
    });
    let add = json!({ "op": "addHost", "hostId": "h", "connection": connection });
    let added = router.handle_request("remote", add, None).await;
    assert!(added.is_ok(), "{added:?}");
    // This refusal is the router's own. 0.74.0 sends any method on to the host.
    let ask = json!({ "op": "helper", "hostId": "h", "method": "dance", "params": {} });
    let error = router
        .handle_request("remote", ask, None)
        .await
        .unwrap_err();
    assert_eq!(error.message, "unknown helper method: dance");
}

#[tokio::test]
async fn a_host_is_installed_on_with_the_ssh_it_was_given() {
    let programs = Arc::new(Asked::default());
    let env = Arc::new(Default::default);
    let install = crate::hosting::remote_host_service::ssh_install(env, programs.clone());
    let target = SshTarget {
        ssh_path: "/usr/bin/ssh".to_owned(),
        args: vec!["dev@example.com".to_owned()],
    };
    assert!(install(target, Vec::new()).await.is_err());
    let started = lock(&programs.0);
    assert_eq!(started[0].program, "/usr/bin/ssh");
    assert!(started[0].args.iter().any(|arg| arg == "dev@example.com"));
}

/// One direction of a connection in memory.
struct Toward(tokio::sync::mpsc::UnboundedSender<Bytes>);

impl LinkStream for Toward {
    fn write(&mut self, bytes: Bytes) {
        // An end that is gone takes nothing.
        let _ = self.0.send(bytes);
    }

    fn queued_bytes(&self) -> usize {
        0
    }

    fn end(&mut self, _destroy_after: Duration) {}

    fn destroy(&mut self) {}
}

/// A helper on the far end of a new connection. It holds no session, and says `ports` of what listens.
fn answering(ports: Value) -> Connection {
    let (to_link, mut from_helper) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
    let (to_helper, mut from_link) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
    let (events, input) = tokio::sync::mpsc::channel(64);
    tokio::spawn(async move {
        while let Some(bytes) = from_helper.recv().await {
            if events.send(StreamEvent::Data(bytes)).await.is_err() {
                return;
            }
        }
    });
    let mut helper = ResumeEndpoint::new(EndpointOptions {
        role: Role::Helper,
        protocol: ProtocolRange { min: 1, max: 1 },
        identity: serde_json::Map::new(),
        vets_peers: false,
        limits: EndpointLimits::default(),
    });
    let id = helper.attach(Box::new(Toward(to_link)), 0);
    tokio::spawn(async move {
        while let Some(bytes) = from_link.recv().await {
            helper.receive(id, &bytes);
            while let Some(event) = helper.next_event(0) {
                let Event::Message {
                    json: Some(asked), ..
                } = event
                else {
                    continue;
                };
                let result = match asked["method"].as_str() {
                    Some("snapshot") => json!({
                        "ownerEpoch": 1, "daemonPid": 4000, "daemonStartedAt": "", "sessions": [],
                    }),
                    Some("listeningPorts") => json!({ "ports": ports }),
                    _ => continue,
                };
                let reply =
                    json!({ "t": "reply", "id": asked["id"], "ok": true, "result": result });
                helper.send(&reply, &[], 0).unwrap();
            }
        }
    });
    Connection {
        output: Box::new(Toward(to_helper)),
        input,
    }
}

/// A router with one host, `h`, whose helper answers.
async fn with_a_helper(ports: Value, told: &Told) -> HostRouter {
    let (lines, reports) = (told.clone(), told.clone());
    let router = HostRouter::new(HostRouterOptions {
        core: Arc::new(Core {
            told: told.clone(),
            children: 0,
        }),
        emit: Arc::new(|_| {}),
        connect_to: Arc::new(move |_| {
            let ports = ports.clone();
            Arc::new(move || {
                let connection = answering(ports.clone());
                Box::pin(std::future::ready(Ok(connection)))
            })
        }),
        log: Arc::new(move |line| lines.tell("log", line)),
        report_handled: Arc::new(move |code, error| {
            reports.tell("report", json!([code, error.name]));
        }),
        reconnect: Reconnect {
            initial_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(400),
        },
        clock: Arc::new(|| 1_000_000),
        programs: Arc::new(NoPrograms),
        env: Arc::new(Default::default),
    });
    let connection = json!({
        "sshPath": "ssh", "args": [], "remoteCommand": "helper", "installId": "i", "label": "l",
    });
    let add = json!({ "op": "addHost", "hostId": "h", "connection": connection });
    router.handle_request("remote", add, None).await.unwrap();
    router
}

fn nothing_told() -> Told {
    Told {
        started: Instant::now(),
        entries: Arc::default(),
    }
}

#[tokio::test(start_paused = true)]
async fn what_listens_on_a_host_and_what_was_taken_back_come_as_the_host_says() {
    let told = nothing_told();
    let router = with_a_helper(json!([3000, 8080]), &told).await;
    let ports = listening_ports(Arc::downgrade(&router.0), "h".to_owned()).await;
    assert_eq!(ports.unwrap(), [3000, 8080]);
    let sessions = json!([{ "sessionId": "s1", "ptyId": 1 }]);
    let adopt = json!({ "op": "adopt", "hostId": "h", "sessions": sessions });
    let taken = router.handle_request("remote", adopt, None).await.unwrap();
    assert_eq!(
        taken,
        Some(json!([{ "sessionId": "s1", "rejoined": false }]))
    );
}

/// An answer that cannot be read is a fault of the app, and is told of as one.
#[tokio::test(start_paused = true)]
async fn a_forward_that_cannot_look_says_so_and_reports_the_fault() {
    let told = nothing_told();
    let router = with_a_helper(json!(5), &told).await;
    let forward = json!({ "op": "setForwards", "hostId": "h", "ports": [3000] });
    router
        .handle_request("remote", forward, None)
        .await
        .unwrap();
    let said = |key: &'static str| {
        let entries = lock(&told.entries);
        entries.iter().find_map(|entry| entry.get(key).cloned())
    };
    let reported = async {
        while said("report").is_none() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), reported)
        .await
        .unwrap();
    assert_eq!(
        said("report"),
        Some(json!(["port_forward_poll", "TypeError"]))
    );
    let logged = async {
        loop {
            let is_there = lock(&told.entries).iter().any(|entry| {
                entry["log"].as_str().is_some_and(|line| {
                    line.starts_with("[forward] could not list the ports listening on h: ")
                })
            });
            if is_there {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), logged)
        .await
        .unwrap();
}
