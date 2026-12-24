use super::*;
use kangentic_analytics_push::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::testing::{advance, describe_error, settle};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Lease {
    port: u16,
    project_id: String,
}

#[derive(Clone, Deserialize)]
struct Project {
    id: String,
    remote: Option<kangentic_shared_types::ProjectRemote>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum Step {
    Leases { are: Option<Vec<Lease>> },
    Projects { are: Vec<Project> },
    Schedule,
    Resend,
    Sync,
    ResendHost { host: String },
    HostOf { project: String },
    Status { host: String },
    Answer { with: Option<Value> },
    Refuse { message: String },
    Advance { ms: u64 },
}

/// A request that waits for a step to end it.
type Held = oneshot::Sender<Result<Option<Value>>>;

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

impl Reporter for Told {
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        assert_eq!((source, ran_for), (ReportSource::Host, None));
        self.tell(
            "report",
            json!([describe_error(error), { "tags": { "stage": stage } }]),
        );
        false
    }
}

#[tokio::test(start_paused = true)]
async fn tells_each_host_its_ports() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "port-forward-plan") {
        let told = Told {
            started: Instant::now(),
            entries: Arc::default(),
        };
        let leases: Arc<Mutex<Option<Vec<Lease>>>> = Arc::new(Mutex::new(Some(Vec::new())));
        let projects: Arc<Mutex<Vec<Project>>> = Arc::default();
        let requests: Arc<Mutex<VecDeque<Held>>> = Arc::default();
        let (leased, listed, held) = (leases.clone(), projects.clone(), requests.clone());
        let (sends, lines) = (told.clone(), told.clone());
        let plan = PortForwardPlan::new(PortForwardPlanDeps {
            leases: Arc::new(move || {
                let leases = lock(&leased).clone();
                let leases = leases.ok_or_else(|| HostError::new("the ledger cannot be read"))?;
                let lease = |Lease { port, project_id }| PortLease { port, project_id };
                Ok(leases.into_iter().map(lease).collect())
            }),
            projects: Arc::new(move || {
                let projects = lock(&listed).clone().into_iter();
                Ok(projects
                    .map(|project| ProjectHost {
                        project_id: project.id,
                        host_id: project.remote.map(|remote| remote.host_id),
                    })
                    .collect())
            }),
            send: Arc::new(move |request| {
                sends.tell("request", json!(request));
                let (sender, receiver) = oneshot::channel();
                lock(&held).push_back(sender);
                Box::pin(async move { receiver.await.unwrap() })
            }),
            log: Arc::new(move |line| lines.tell("log", line)),
            reporter: Arc::new(told.clone()),
        });
        let finish = |outcome| {
            if let Some(request) = lock(&requests).pop_front() {
                request.send(outcome).unwrap();
            }
        };
        for step in case.argument::<Vec<Step>>(0) {
            let told = told.clone();
            match step {
                Step::Leases { are } => *lock(&leases) = are,
                Step::Projects { are } => *lock(&projects) = are,
                Step::Schedule => plan.schedule(),
                Step::Resend => plan.resend(),
                Step::ResendHost { host } => plan.resend_host(&host),
                Step::Sync => {
                    let synced = plan.sync_now();
                    tokio::spawn(async move {
                        synced.await;
                        told.tell("synced", true);
                    });
                }
                Step::HostOf { project } => {
                    told.tell("hostOf", json!(plan.host_of_project(&project).unwrap()))
                }
                Step::Status { host } => {
                    let status = plan.status_of(&host);
                    tokio::spawn(async move { told.tell("status", json!(status.await)) });
                }
                Step::Answer { with } => finish(Ok(with)),
                Step::Refuse { message } => finish(Err(HostError::new(message))),
                Step::Advance { ms } => advance(ms).await,
            }
            settle().await;
        }
        case.assert_returns(&*lock(&told.entries));
    }
}
