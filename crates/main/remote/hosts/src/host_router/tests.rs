use super::*;
use kangentic_port_fixtures::load;
use kangentic_remote_link::link::PortListener;
use kangentic_remote_link::process::{ProgramStart, RunningProgram};
use kangentic_remote_link::protocol::messages::PortMessage;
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
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-router") {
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
