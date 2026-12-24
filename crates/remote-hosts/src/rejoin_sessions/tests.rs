use std::sync::Mutex;

use kangentic_analytics_push::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::load;
use kangentic_remote_link::protocol::messages::HostInfo;
use kangentic_shared_types::ProjectRemote;
use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::host_agent_probe::{HostAgentProbe, HostAgentStatus};
use crate::host_files::HostFiles;
use crate::lock;
use crate::remote_launch::LaunchHosts;
use crate::testing::{FakeAccess, describe_error, outcome_of, run_in_order};

fn now<T: Send + 'static>(value: T) -> Later<T> {
    Box::pin(std::future::ready(value))
}
struct TellReports(Arc<Mutex<Vec<Value>>>);

impl Reporter for TellReports {
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        assert_eq!((source, ran_for), (ReportSource::Host, None));
        lock(&self.0).push(json!({ "report": [describe_error(error), { "tags": { "stage": stage } }] }));
        false
    }
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Listed {
    Sessions(IndexMap<String, bool>),
    Fails(String),
}

#[test]
fn each_record_that_ran_on_a_host_is_taken_back_pending_or_gone() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "rejoin-sessions") {
        let records: Vec<SessionRecord> = case.argument(0);
        let hosts: IndexMap<String, Listed> = case.argument(1);
        let adopts: IndexMap<String, String> = case.argument(2);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (snapshots, taken, lines) = (asked.clone(), asked.clone(), asked.clone());
        let deps = RejoinDeps {
            snapshot: Arc::new(move |host_id| {
                lock(&snapshots).push(json!(["snapshot", host_id]));
                now(match &hosts[host_id] {
                    Listed::Fails(message) => Err(HostError::new(message)),
                    Listed::Sessions(sessions) => Ok(snapshot_of(sessions)),
                })
            }),
            adopt: Arc::new(move |record| {
                lock(&taken).push(json!(["adopt", record.id]));
                now(match adopts.get(&record.id).map(String::as_str) {
                    None => Ok(Some(session(&record.id))),
                    Some("lost") => Ok(None),
                    Some(message) => Err(HostError::new(message)),
                })
            }),
            reporter: Arc::new(TellReports(asked.clone())),
            log: Arc::new(move |line: &str| lock(&lines).push(json!({ "log": line }))),
        };
        run_in_order(async {
            let outcomes = rejoin_running_remote_sessions(&records, &deps).await;
            let outcomes: Vec<_> = outcomes.iter().collect();
            case.assert_returns(&json!({ "outcomes": outcomes, "asked": *lock(&asked) }));
        });
    }
}

fn snapshot_of(sessions: &IndexMap<String, bool>) -> HelperSnapshot {
    let entry = |(id, alive): (&String, &bool)| {
        json!({
            "sessionId": id, "taskId": null, "projectId": "project-1", "pid": 5000, "alive": alive,
            "exitCode": null, "wirePtyId": null, "inAltScreen": false,
        })
    };
    let sessions: Vec<_> = sessions.iter().map(entry).collect();
    let snapshot = json!({ "ownerEpoch": 1, "daemonPid": 4000, "daemonStartedAt": "", "sessions": sessions });
    serde_json::from_value(snapshot).unwrap()
}
fn session(id: &str) -> Session {
    serde_json::from_value(json!({
        "id": id, "taskId": "task-1", "projectId": "project-1", "pid": null, "status": "running",
        "shell": "fish", "cwd": "/data/shell", "startedAt": "2026-01-01T00:00:00.000Z", "exitCode": null,
        "resuming": false, "agentSessionId": null,
    }))
    .unwrap()
}

#[derive(Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AdoptSetting {
    exit: Option<Vec<ExitSequenceStep>>,
    no_resolver: bool,
    no_cli: bool,
    fails: Option<String>,
    removed: bool,
}
#[derive(Default, Clone)]
struct FakeProject {
    setting: AdoptSetting,
    platform: Option<Platform>,
    taken: Arc<Mutex<Vec<Value>>>,
}

impl LaunchHosts for FakeProject {
    fn remote_of_project_path(&self, project_path: &str) -> Result<Option<ProjectRemote>> {
        Ok(project_path.ends_with("shell").then(|| ProjectRemote {
            host_id: "host-a".to_owned(),
            path: "/home/dev/api".to_owned(),
        }))
    }

    fn host_info(&self, _: &str) -> Later<Result<HostInfo>> {
        now(Ok(HostInfo {
            home: "/home/dev".to_owned(),
            shell_path: "/usr/bin/fish".to_owned(),
            shell_name: "fish".to_owned(),
        }))
    }

    fn files(&self, _: &str) -> Arc<dyn HostFiles> {
        Arc::new(FakeAccess(Arc::default()))
    }

    fn home_mirror(&self, _: &str) -> String {
        "/data/mirror".to_owned()
    }

    fn probe_agent(&self, _: &str, _: &str) -> Later<HostAgentProbe> {
        now(HostAgentProbe {
            status: HostAgentStatus::Found,
            version: None,
            detail: None,
        })
    }

    fn host_name(&self, _: &str) -> Result<Option<String>> {
        Ok(Some("Lab box".to_owned()))
    }

    fn is_host_removed(&self, _: &str) -> Result<bool> {
        Ok(self.setting.removed)
    }

    fn is_host_updating(&self, _: &str) -> bool {
        false
    }
}

impl RecordAdopterHost for FakeProject {
    fn agent_by_session_type(&self, session_type: &str) -> Option<AgentOfRecord> {
        (session_type == "fake_agent").then(|| AgentOfRecord {
            name: "fake".to_owned(),
            display_name: "Fake agent".to_owned(),
            remote_cli_name: (!self.setting.no_cli).then(|| "fake".to_owned()),
            exit_sequence: self.setting.exit.clone(),
        })
    }

    fn recorded_pty_grid(&self, record: &SessionRecord) -> Option<SpawnSessionInputRestoredGrid> {
        let (cols, rows) = (record.last_pty_cols?, record.last_pty_rows?);
        Some(SpawnSessionInputRestoredGrid { cols, rows })
    }

    fn session_output_paths(&self, session_directory: &str) -> SessionOutputPaths {
        let platform = self.platform.unwrap();
        SessionOutputPaths {
            status_output_path: platform.join(&[session_directory, "status.json"]),
            events_output_path: platform.join(&[session_directory, "events.jsonl"]),
        }
    }

    fn adopt_remote_session(&self, adoption: RemoteSessionAdoption) -> Later<Result<Option<Session>>> {
        let mut parts = json!(adoption);
        parts["parserOf"] = json!(adoption.input.agent_name);
        parts.as_object_mut().unwrap().sort_keys();
        lock(&self.taken).push(parts);
        now(match &self.setting.fails {
            Some(message) => Err(HostError::new(message)),
            None => Ok(None),
        })
    }
}

fn adoptions_are_the_originals(fixture: &str, platform: Platform) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let project = FakeProject {
            setting: case.argument(2),
            platform: Some(platform),
            taken: Arc::default(),
        };
        let resolver = (!project.setting.no_resolver).then(|| RemoteLaunchResolver {
            hosts: Arc::new(project.clone()),
            platform,
        });
        let adopter = RecordAdopter {
            host: Arc::new(project.clone()),
            resolver,
            platform,
            project_id: "project-1".to_owned(),
            project_path: case.argument(0),
        };
        run_in_order(async {
            let outcome = outcome_of(&adopter.adopt(case.argument(1)).await);
            case.assert_returns(&json!({ "outcome": outcome, "taken": *lock(&project.taken) }));
        });
    }
}

#[test]
fn a_record_is_taken_back_as_before_on_linux() {
    adoptions_are_the_originals("record-adopter-linux", Platform::Linux);
}

#[test]
fn a_record_is_taken_back_as_before_on_windows() {
    adoptions_are_the_originals("record-adopter-win32", Platform::Windows);
}
