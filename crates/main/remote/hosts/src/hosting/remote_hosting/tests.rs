use indexmap::IndexMap;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_analytics::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::{Case, load};
use kangentic_pty_lifecycle::remote_sessions::{LetGoTerminal, LiveRefusalInput};
use kangentic_pty_lifecycle::spawn::start_error::{LiveRefusalOutcome, OldKill};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::host_installer::{
    HostArch, HostAsset, HostInstallErrorCode, HostInstallStep, InstalledHost,
};
use kangentic_remote_link::process::{ProgramStart, RunningProgram};
use kangentic_remote_link::protocol::messages::{HelperMethod, RemoteHostRequest};
use kangentic_shared_types::SshHost;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use super::*;
use crate::disk::MemoryDisk;
use crate::error::InstallFailure;
use crate::files::host_assets::{HostProgramProblem, HostProgramRead};
use crate::hosting::port_forward_plan::PortLease;
use crate::hosting::program_update::{
    EndedTerminal, HeldRemoteSession, HeldSessionKind, Restartability, SessionsByProject,
    StillEligible, SuspendOutcome, TerminalEnd,
};
use crate::lock;
use crate::report::{ReportSource, tags_of};
use crate::sessions::live_spawn_refusal::settle_live_refusal;
use crate::sessions::remote_launch::LaunchAgent;
use crate::testing::{
    Answer, Answers, describe_error, outcome_of, run_in_order, settle, settle_in_order,
};

const START_MS: u64 = 1_000_000;
const TICK_MS: u64 = 250;
const HOST: &str = "host-1-of-two";
const APP: &str = "1.0.0";
const TERMINAL: &str = "terminal-1";

#[derive(Default, Deserialize)]
#[serde(default)]
struct RowSetting {
    id: Option<String>,
    destination: Option<String>,
    key_path: Option<String>,
    removed_at: Option<String>,
}

#[derive(Deserialize)]
struct ProjectSetting {
    id: String,
    path: String,
    host: Option<String>,
    folder: Option<String>,
    #[serde(default)]
    hidden: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Setting {
    hosts: Option<Vec<RowSetting>>,
    #[serde(deserialize_with = "present")]
    asset: Option<Option<String>>,
    problem: Option<String>,
    may_arrive: bool,
    updates: bool,
    projects: Vec<ProjectSetting>,
    leases: Vec<(u16, String)>,
}

fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fails {
    name: Option<String>,
    message: String,
    code: Option<String>,
    step: Option<String>,
    exit_code: Option<i64>,
    host_arch: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum HostingStep {
    Answer {
        method: String,
        #[serde(default)]
        always: bool,
        #[serde(flatten)]
        answer: Answer,
    },
    Hold {
        method: String,
    },
    Unhold {
        method: String,
    },
    Free,
    Connect,
    ConnectAll,
    Disconnect,
    ExpectFirst,
    HoldStarts,
    ReleaseStarts,
    Consider,
    Supports,
    Restarted,
    Change,
    Link {
        state: String,
        detail: Option<String>,
    },
    Row {
        #[serde(default)]
        gone: bool,
        removed_at: Option<String>,
    },
    RowsFail {
        message: String,
    },
    Leases {
        leases: Vec<(u16, String)>,
    },
    Asset {
        version: Option<String>,
        problem: Option<String>,
    },
    Program {
        version: String,
    },
    Terminal {
        alive: Option<bool>,
        safe: Option<bool>,
    },
    Whose {
        path: String,
    },
    Launch {
        path: String,
        #[serde(default)]
        removes: bool,
    },
    Probe {
        cli: String,
    },
    Advance {
        ms: u64,
    },
}

#[derive(Deserialize)]
struct Step {
    host: Option<String>,
    #[serde(flatten)]
    step: HostingStep,
}

struct State {
    rows: Vec<SshHost>,
    rows_fail: Option<String>,
    leases: Vec<(u16, String)>,
    version: String,
    /// What a look for this app's program finds.
    program: HostProgramRead,
    daemon_pid: i64,
    is_terminal_alive: bool,
    is_terminal_safe: bool,
    agents_may_differ: bool,
    listener: Option<Arc<dyn Fn() + Send + Sync>>,
    records: Option<HashSet<String>>,
    let_go: IndexMap<String, LetGoTerminal>,
}

struct World {
    started: tokio::time::Instant,
    calls: Mutex<Vec<Value>>,
    state: Mutex<State>,
    answers: Answers<&'static str>,
    projects: Vec<ProjectSetting>,
}

impl World {
    fn at(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap()
    }

    fn tell(&self, call: Value) {
        let Value::Array(mut call) = call else {
            panic!("a call is a list")
        };
        call.insert(0, self.at().into());
        lock(&self.calls).push(call.into());
    }

    fn sessions(&self, host_id: &str) -> Vec<RemoteSessionRoute> {
        let route = RemoteSessionRoute {
            session_id: TERMINAL.to_owned(),
            pty_id: 7,
        };
        let is_alive = host_id == HOST && lock(&self.state).is_terminal_alive;
        is_alive.then_some(route).into_iter().collect()
    }

    fn read_rows<T>(&self, read: impl FnOnce(&[SshHost]) -> T) -> Result<T> {
        let state = lock(&self.state);
        match &state.rows_fail {
            Some(message) => Err(HostError::new(message)),
            None => Ok(read(&state.rows)),
        }
    }

    fn projects(&self, hidden_too: bool) -> Vec<Project> {
        let listed = self
            .projects
            .iter()
            .filter(|project| hidden_too || !project.hidden);
        listed
            .map(|project| Project {
                id: project.id.clone(),
                name: String::new(),
                path: project.path.clone(),
                github_url: None,
                default_agent: String::new(),
                default_model: None,
                default_effort: None,
                group_id: None,
                position: 0_u32.into(),
                remote: Some(project.host.as_ref().map(|host_id| {
                    ProjectRemote {
                        host_id: host_id.clone(),
                        path: project
                            .folder
                            .clone()
                            .unwrap_or_else(|| "/home/dev/app".to_owned()),
                    }
                })),
                last_opened: String::new(),
                created_at: String::new(),
            })
            .collect()
    }

    fn usual_answer(&self, request: &Value) -> Value {
        if request["op"] != "helper" {
            return Value::Null;
        }
        let sessions = self.sessions(request["hostId"].as_str().unwrap());
        let state = lock(&self.state);
        match request["method"].as_str().unwrap() {
            "hostInfo" => {
                json!({ "home": "/home/dev", "shellPath": "/bin/bash", "shellName": "bash" })
            }
            "programInfo" => json!({
                "version": state.version, "startedAt": "", "liveSessions": sessions.len(), "installedVersions": [],
            }),
            "pruneVersions" => json!({ "removed": [] }),
            "snapshot" => {
                let records = sessions.iter().map(|session| {
                    json!({
                        "sessionId": session.session_id, "taskId": null, "projectId": "project-1", "pid": 4100,
                        "alive": true, "exitCode": null, "wirePtyId": null, "inAltScreen": false,
                    })
                });
                json!({
                    "ownerEpoch": 1, "daemonPid": state.daemon_pid, "daemonStartedAt": "",
                    "sessions": records.collect::<Vec<_>>(),
                })
            }
            "runCommand" => {
                let stdout = match script_of(request) {
                    None => "2.1.0 (Agent)\n",
                    Some("kangentic-list") => "4100\n",
                    Some("kangentic-wait") => "0\n",
                    Some("kangentic-stop") => "kangentic-stop:scheduled\n",
                    Some(other) => panic!("{other} is no script of an update"),
                };
                json!({ "code": 0, "stdout": stdout, "stderr": "", "timedOut": false })
            }
            "removeFiles" => json!({ "removed": 1 }),
            other => panic!("no answer to {other}"),
        }
    }
}

/// The name of the script that a request runs in the host's `sh`.
fn script_of(request: &Value) -> Option<&str> {
    let params = &request["params"];
    (params["file"] == "sh").then(|| params["args"][2].as_str().unwrap())
}

#[derive(Clone)]
struct Fake(Arc<World>);

impl HostRows for Fake {
    fn list(&self) -> Result<Vec<SshHost>> {
        self.0.read_rows(|rows| {
            let kept = rows.iter().filter(|row| row.removed_at.is_none());
            kept.cloned().collect()
        })
    }

    fn get_by_id(&self, host_id: &str) -> Result<Option<SshHost>> {
        self.0
            .read_rows(|rows| rows.iter().find(|row| row.id == host_id).cloned())
    }

    fn list_removed(&self) -> Result<Vec<SshHost>> {
        panic!("no test asks this")
    }

    fn create(&self, _: &str, _: &str) -> Result<SshHost> {
        panic!("no test asks this")
    }

    fn mark_removed(&self, _: &str) -> Result<()> {
        panic!("no test asks this")
    }

    fn restore(&self, _: &str, _: &str) -> Result<Option<SshHost>> {
        panic!("no test asks this")
    }

    fn set_key(&self, _: &str, _: Option<&str>, _: bool) -> Result<()> {
        panic!("no test asks this")
    }

    fn rename(&self, _: &str, _: &str) -> Result<()> {
        panic!("no test asks this")
    }

    fn set_destination(&self, _: &str, _: &str) -> Result<()> {
        panic!("no test asks this")
    }

    fn delete(&self, _: &str) -> Result<()> {
        panic!("no test asks this")
    }
}

impl HostedProjects for Fake {
    fn list(&self) -> Result<Vec<Project>> {
        Ok(self.0.projects(false))
    }

    fn list_including_hidden(&self) -> Result<Vec<Project>> {
        Ok(self.0.projects(true))
    }

    fn running_remote_records(&self, _project_id: &str) -> Result<Option<HashSet<String>>> {
        Ok(lock(&self.0.state).records.clone())
    }
}

/// Tells the state of the host as well, which only the finished hosting knows.
struct Events {
    world: Arc<World>,
    status: Arc<Mutex<Option<HostStatusBook>>>,
}

impl HostEvents for Events {
    fn host_changed(&self, host_id: &str) {
        let status = lock(&self.status).clone().unwrap().get(host_id).unwrap();
        self.world.tell(json!(["status", host_id, status]));
    }

    fn agents_may_differ(&self, _host_id: &str) {
        lock(&self.world.state).agents_may_differ = true;
    }

    fn first_connected(&self, host_id: &str) -> Later<()> {
        self.world.tell(json!(["first connected", host_id]));
        let recovered = self
            .world
            .answers
            .ask::<Value>("firstConnected", || Ok(Value::Null));
        Box::pin(async move { drop(recovered.await) })
    }

    fn reconnected(&self, host_id: &str) -> Later<()> {
        self.world.tell(json!(["reconnected", host_id]));
        Box::pin(async {})
    }
}

impl EndedTerminal for Fake {
    fn start_again(&self) -> Later<Result<()>> {
        self.0.tell(json!(["start again"]));
        Box::pin(async { Ok(()) })
    }

    fn give_up(&self) {
        self.0.tell(json!(["give up"]));
    }
}

impl UpdateSessions for Fake {
    fn live_remote_ptys(&self, host_id: &str) -> Vec<RemoteSessionRoute> {
        self.0.sessions(host_id)
    }

    fn held_sessions(&self, host_id: &str) -> Vec<HeldRemoteSession> {
        let sessions = self.0.sessions(host_id).into_iter();
        sessions
            .map(|session| HeldRemoteSession {
                session_id: session.session_id,
                task_id: None,
                project_id: "project-1".to_owned(),
                kind: HeldSessionKind::CommandTerminal,
            })
            .collect()
    }

    fn is_at_safe_point(&self, _: &HeldRemoteSession) -> Result<bool> {
        self.0.tell(json!(["safe?"]));
        Ok(lock(&self.0.state).is_terminal_safe)
    }

    fn has_start_in_flight(&self) -> bool {
        false
    }

    fn has_fresh_draft(&self, _: &str) -> Later<Result<bool>> {
        self.0.answers.ask("draft", || Ok(false.into()))
    }

    fn suspend_task(
        &self,
        _: &HeldRemoteSession,
        _: StillEligible,
    ) -> Later<Result<SuspendOutcome>> {
        panic!("no task runs")
    }

    fn terminal_restartability(&self, _: &HeldRemoteSession) -> Restartability {
        Restartability::Restart
    }

    fn end_terminal(&self, _: &HeldRemoteSession, _: StillEligible) -> Result<TerminalEnd> {
        self.0.tell(json!(["end terminal"]));
        lock(&self.0.state).is_terminal_alive = false;
        Ok(TerminalEnd::Ended(Arc::new(self.clone())))
    }

    fn end_unused_terminal(&self, _: &HeldRemoteSession) {}

    fn end_shell(&self, _: &HeldRemoteSession) -> Later<Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn resume_tasks(&self, _: SessionsByProject) -> Later<Result<()>> {
        self.0.tell(json!(["resume"]));
        Box::pin(async { Ok(()) })
    }

    fn on_session_change(&self, listener: Arc<dyn Fn() + Send + Sync>) -> Release {
        lock(&self.0.state).listener = Some(listener);
        let world = self.0.clone();
        Box::new(move || lock(&world.state).listener = None)
    }
}

impl Reporter for Fake {
    fn report(
        &self,
        _source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        let mut options = json!({ "tags": tags_of(error, stage) });
        if let Some(ran_for) = ran_for {
            options["detailTags"] = json!({ "ran_for": ran_for.as_str() });
        }
        self.0
            .tell(json!(["report", describe_error(error), options]));
        false
    }
}

fn install_error(fails: Fails) -> HostError {
    let mut error = HostError::named(fails.name.as_deref().unwrap_or("Error"), fails.message);
    let code = match fails.code.as_deref() {
        None => return error,
        Some("checksum") => HostInstallErrorCode::Checksum,
        Some("unsupported-os") => HostInstallErrorCode::UnsupportedOs,
        Some("unsupported-arch") => HostInstallErrorCode::UnsupportedArch,
        Some("failed") => HostInstallErrorCode::Failed,
        Some(other) => panic!("{other} is no code of an install"),
    };
    let step = match fails.step.as_deref() {
        Some("probe") => HostInstallStep::Probe,
        Some("asset") => HostInstallStep::Asset,
        Some("install") => HostInstallStep::Install,
        other => panic!("{other:?} is no step of an install"),
    };
    error.error.code = fails.code;
    error.install = Some(InstallFailure {
        code,
        step,
        exit_code: fails.exit_code,
        host_arch: fails.host_arch.map(|arch| {
            assert_eq!(arch, "x64");
            HostArch::X64
        }),
    });
    error
}

/// The recorded names live as long as the test, so that an answer's method is a plain word.
fn word(text: &str) -> &'static str {
    text.to_owned().leak()
}

fn link_state(name: &str) -> RemoteLinkState {
    use RemoteLinkState::{Connected, Connecting, Reconnecting, Stopped};
    let states = [Connecting, Connected, Reconnecting, Stopped];
    states
        .into_iter()
        .find(|state| state.as_str() == name)
        .unwrap()
}

fn new_world(setting: &mut Setting) -> Arc<World> {
    let hosts = setting
        .hosts
        .take()
        .unwrap_or_else(|| vec![RowSetting::default()]);
    let rows = hosts.into_iter().map(|host| SshHost {
        id: host.id.unwrap_or_else(|| HOST.to_owned()),
        name: "Lab".to_owned(),
        destination: host.destination.unwrap_or_else(|| "dev@lab".to_owned()),
        key_path: host.key_path,
        key_created: false,
        created_at: String::new(),
        removed_at: host.removed_at,
        reveal_pending: false,
    });
    Arc::new(World {
        started: tokio::time::Instant::now(),
        calls: Mutex::default(),
        state: Mutex::new(State {
            rows: rows.collect(),
            rows_fail: None,
            leases: std::mem::take(&mut setting.leases),
            version: APP.to_owned(),
            program: program_of(
                setting.asset.take().unwrap_or_else(|| Some(APP.to_owned())),
                setting.problem.take(),
            ),
            daemon_pid: 4000,
            is_terminal_alive: false,
            is_terminal_safe: true,
            agents_may_differ: false,
            listener: None,
            records: None,
            let_go: IndexMap::new(),
        }),
        answers: Answers::default(),
        projects: std::mem::take(&mut setting.projects),
    })
}

fn sender(world: &Arc<World>) -> SendToLinks {
    let world = world.clone();
    Arc::new(move |request: RemoteHostRequest| {
        let request = json!(request);
        match script_of(&request) {
            Some("kangentic-end") => {
                let pids = &request["params"]["args"].as_array().unwrap()[3..];
                world.tell(json!(["hang up", pids]));
            }
            Some(script) => world.tell(json!(["request", { "script": script }])),
            None => world.tell(json!(["request", request])),
        }
        let kind = if request["op"] == "helper" {
            "method"
        } else {
            "op"
        };
        let method = word(request[kind].as_str().unwrap());
        let answering = world.clone();
        world
            .answers
            .ask::<Option<Value>>(method, move || Ok(answering.usual_answer(&request)))
    })
}

fn installer(world: &Arc<World>) -> InstallProgram {
    let world = world.clone();
    Arc::new(move |target, _assets| {
        world.tell(json!(["install", target.args]));
        let usual = json!({ "directory": "/home/dev/.kangentic", "relayCommand": "relay", "installed": true });
        let answer = world.answers.ask::<Value>("install", move || Ok(usual));
        Box::pin(async move {
            let mut answer = answer.await?;
            if let Some(fails) = answer.get_mut("fails") {
                return Err(install_error(serde_json::from_value(fails.take()).unwrap()));
            }
            Ok(InstalledHost {
                directory: "/home/dev/.kangentic".to_owned(),
                relay_command: "relay".to_owned(),
                installed: true,
            })
        })
    })
}

fn program_of(version: Option<String>, problem: Option<String>) -> HostProgramRead {
    use HostProgramProblem::{BadEntry, FileMissing, NoManifest, WrongVersion};
    let assets = version.into_iter().map(|version| HostAsset {
        version,
        sha256: "a".to_owned(),
        arch: HostArch::X64,
        file_path: PathBuf::from("/x"),
        prepare: None,
    });
    let problem = problem.map(|word| {
        let mut all = [BadEntry, FileMissing, NoManifest, WrongVersion].into_iter();
        all.find(|problem| problem.as_str() == word).unwrap()
    });
    HostProgramRead {
        assets: assets.collect(),
        problem,
    }
}

impl LetGoTerminals for Fake {
    fn let_go(&self, _host_id: &str) -> IndexMap<String, LetGoTerminal> {
        lock(&self.0.state).let_go.clone()
    }

    fn kill(&self, host_id: &str, session_id: &str) {
        self.0.tell(json!(["kill", host_id, session_id]));
    }

    fn settle_gone(&self, host_id: &str, session_id: &str, exit_code: Option<i64>) {
        self.0.tell(json!(["gone", host_id, session_id, exit_code]));
    }
}

struct Run {
    world: Arc<World>,
    hosting: Arc<RemoteHosting>,
    releases: Vec<Release>,
}

impl Run {
    fn new(
        mut setting: Setting,
        files: &std::collections::BTreeMap<String, String>,
        platform: Platform,
    ) -> Self {
        let world = new_world(&mut setting);
        let fake = Arc::new(Fake(world.clone()));
        let status = Arc::new(Mutex::new(None));
        let (logged, prompted, leasing, routing) =
            (world.clone(), world.clone(), world.clone(), world.clone());
        let looked_at = world.clone();
        let started = world.started;
        let config_directory = if platform.is_windows() {
            "C:\\data\\config"
        } else {
            "/data/config"
        };
        let hosting = RemoteHosting::new(RemoteHostingDeps {
            platform,
            disk: Arc::new(MemoryDisk::new(files)),
            clock: Arc::new(move || {
                START_MS + u64::try_from(started.elapsed().as_millis()).unwrap()
            }),
            log: Arc::new(move |line| logged.tell(json!(["log", line]))),
            reporter: fake.clone(),
            config_directory: config_directory.to_owned(),
            label: "a test computer".to_owned(),
            ssh: SshPrograms {
                ssh_path: "ssh".to_owned(),
                install: installer(&world),
                capture_key_prompt: Some(Arc::new(move |args| {
                    prompted.tell(json!(["prompt", args]));
                    Box::pin(async { None })
                })),
            },
            program: Arc::new(move || lock(&looked_at.state).program.clone()),
            program_may_arrive: setting.may_arrive,
            rows: fake.clone(),
            projects: fake.clone(),
            leases: Arc::new(move || {
                let state = lock(&leasing.state);
                let leases = state.leases.iter().map(|(port, project_id)| PortLease {
                    port: *port,
                    project_id: project_id.clone(),
                });
                Ok(leases.collect())
            }),
            send: sender(&world),
            live_sessions: Arc::new(move |host_id| routing.sessions(host_id)),
            let_go: fake.clone(),
            events: Arc::new(Events {
                world: world.clone(),
                status: status.clone(),
            }),
            update_sessions: setting
                .updates
                .then(|| fake.clone() as Arc<dyn UpdateSessions>),
            is_rename_onto_held_file: |_| false,
        });
        *lock(&status) = Some(hosting.status.clone());
        Self {
            world,
            hosting: Arc::new(hosting),
            releases: Vec::new(),
        }
    }

    /// Whether each part that answers for a project on a host does so for this path.
    fn whose(&self, path: &str) -> Value {
        let hosting = &self.hosting;
        let remote = hosting.remote_of_project_path(path).unwrap();
        let access = remote.as_ref().map(|remote| {
            let access = (hosting.projects.access)(&remote.host_id).unwrap();
            access.host_id().to_owned()
        });
        json!({
            "remote": remote,
            "git": (hosting.git)(path).is_some(),
            "worktrees": hosting.worktrees.worktrees_of(path).unwrap().is_some(),
            "access": access,
        })
    }

    fn launch(&self, path: String, removes: bool) {
        let (world, hosting) = (self.world.clone(), self.hosting.clone());
        tokio::spawn(async move {
            let agent = LaunchAgent {
                display_name: "Agent",
                remote_cli_name: Some("agent"),
            };
            let resolved = hosting.launches.resolve(Some(&path), &path, agent).await;
            let mut told = Ok(None);
            match resolved {
                Err(error) => told = Err(error),
                Ok(None) => {}
                Ok(Some(launch)) => {
                    let CliPlace::Ssh(place) = launch.target.place() else {
                        panic!("a host is reached over SSH")
                    };
                    if removes {
                        let file = "/home/dev/.agent.json".to_owned();
                        let expect =
                            indexmap::IndexMap::from([(file.clone(), "as it was".to_owned())]);
                        let files = place.files.as_ref().unwrap();
                        files.remove_files(vec![file], Some(expect)).await.unwrap();
                    }
                    let shown = json!({ "home": place.home, "localHome": place.local_home, "remote": launch.remote });
                    told = Ok(Some(shown));
                }
            }
            world.tell(json!(["launch", outcome_of(&told)]));
        });
    }
    async fn step(&mut self, Step { host, step }: Step) {
        let host = host.unwrap_or_else(|| HOST.to_owned());
        let (world, hosting) = (self.world.clone(), self.hosting.clone());
        match step {
            HostingStep::Answer {
                method,
                always,
                answer,
            } => world.answers.queue(word(&method), answer, always),
            HostingStep::Hold { method } => world.answers.hold(word(&method)),
            HostingStep::Unhold { method } => world.answers.unhold(word(&method)),
            HostingStep::Free => world.answers.free(),
            HostingStep::Connect => {
                let connected = hosting.connect_host(&host);
                tokio::spawn(async move {
                    connected.await;
                    world.tell(json!(["tried", host]));
                });
            }
            HostingStep::ConnectAll => {
                tokio::spawn(async move {
                    let outcome = hosting.connect_all().await;
                    world.tell(json!(["tried all", outcome_of(&outcome)]));
                });
            }
            HostingStep::Disconnect => {
                tokio::spawn(hosting.disconnect(&host));
            }
            HostingStep::ExpectFirst => hosting.expect_first_connect(&host),
            HostingStep::HoldStarts => self.releases.push(hosting.hold_starts(&host)),
            HostingStep::ReleaseStarts => self.releases.remove(0)(),
            HostingStep::Consider => hosting.consider_program_update(&host),
            HostingStep::Supports => {
                let supports = hosting.service.supports(&host, HelperMethod::RetireIfIdle);
                world.tell(json!(["supports", supports]));
            }
            HostingStep::Restarted => hosting.links_were_lost(),
            HostingStep::Change => {
                let listener = lock(&world.state).listener.clone();
                if let Some(listener) = listener {
                    listener();
                    listener();
                }
            }
            HostingStep::Link { state, detail } => {
                hosting.note_link(&host, link_state(&state), detail.as_deref());
                settle_in_order().await;
                if std::mem::take(&mut lock(&world.state).agents_may_differ) {
                    world.tell(json!(["agents may differ", host]));
                }
            }
            HostingStep::Row { gone, removed_at } => {
                let rows = &mut lock(&world.state).rows;
                if gone {
                    rows.retain(|row| row.id != host);
                } else {
                    let row = rows.iter_mut().find(|row| row.id == host).unwrap();
                    row.removed_at = removed_at;
                }
            }
            HostingStep::RowsFail { message } => lock(&world.state).rows_fail = Some(message),
            HostingStep::Leases { leases } => {
                lock(&world.state).leases = leases;
                hosting.forwards.schedule();
            }
            HostingStep::Asset { version, problem } => {
                lock(&world.state).program = program_of(version, problem);
            }
            HostingStep::Program { version } => {
                let mut state = lock(&world.state);
                state.version = version;
                state.daemon_pid += 1;
            }
            HostingStep::Terminal { alive, safe } => {
                let mut state = lock(&world.state);
                state.is_terminal_alive = alive.unwrap_or(state.is_terminal_alive);
                state.is_terminal_safe = safe.unwrap_or(state.is_terminal_safe);
            }
            HostingStep::Whose { path } => world.tell(json!(["whose", path, self.whose(&path)])),
            HostingStep::Launch { path, removes } => self.launch(path, removes),
            HostingStep::Probe { cli } => {
                tokio::spawn(async move {
                    let probe = hosting.probe_agent(HOST, &cli).await;
                    world.tell(json!(["probe", probe]));
                });
            }
            HostingStep::Advance { ms } => {
                for _ in 0..ms / TICK_MS {
                    tokio::time::advance(Duration::from_millis(TICK_MS)).await;
                    settle().await;
                }
            }
        }
        settle_in_order().await;
    }
}

fn runs_as_before(case: &Case, platform: Platform) {
    run_in_order(async {
        let mut run = Run::new(case.argument(0), case.files(), platform);
        for step in case.argument::<Vec<Step>>(1) {
            run.step(step).await;
        }
        let calls = lock(&run.world.calls).clone();
        case.assert_returns(&calls);
    });
}

#[test]
fn hosts_are_connected_and_taken_up_as_before() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "hosting") {
        runs_as_before(&case, Platform::Linux);
    }
}

#[test]
fn a_first_connection_is_tried_again_when_ssh_died_or_the_program_may_still_arrive() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "newer/hosting-first-connect") {
        runs_as_before(&case, Platform::Linux);
    }
}

#[test]
fn a_project_is_found_by_its_folder_as_before() {
    for (name, platform) in [
        ("hosting-paths-linux", Platform::Linux),
        ("hosting-paths-win32", Platform::Windows),
    ] {
        for case in load(env!("CARGO_MANIFEST_DIR"), name) {
            runs_as_before(&case, platform);
        }
    }
}

/// `remote-hosting-live-refusal.test.ts`. The recorder has no real database, so no run records this.
#[test]
fn only_a_terminal_that_no_record_names_is_hung_up() {
    let terminal = |session_id: &str, task_id: &str, pid: i64| {
        json!({
            "sessionId": session_id, "taskId": task_id, "projectId": "project-1", "pid": pid, "alive": true,
            "exitCode": null, "wirePtyId": null, "inAltScreen": false,
        })
    };
    let sessions = [
        terminal("stray", "task-1", 4100),
        terminal("waiting", "task-2", 4200),
    ];
    let both =
        json!({ "ownerEpoch": 1, "daemonPid": 1, "daemonStartedAt": "", "sessions": sessions });
    let done = json!({ "code": 0, "stdout": "", "stderr": "", "timedOut": false });
    let answer = |value: &Value| Answer {
        value: Some(value.clone()),
        throws: None,
        code: None,
    };
    let input = LiveRefusalInput {
        host_id: HOST.to_owned(),
        task_id: "task-1".to_owned(),
        project_id: "project-1".to_owned(),
        session_id: "session-new".to_owned(),
    };
    let settle_with = |records: Option<HashSet<String>>, stays: bool| {
        let mut told = None;
        run_in_order(async {
            let run = Run::new(Setting::default(), &Default::default(), Platform::Linux);
            lock(&run.world.state).records = records;
            for _ in 0..2 {
                run.world.answers.queue("snapshot", answer(&both), stays);
            }
            run.world.answers.queue("runCommand", answer(&done), false);
            let (wait, poll) = (Duration::from_secs(5), Duration::from_millis(250));
            let settled = settle_live_refusal(&*run.hosting.refusals, &input, wait, poll).await;
            assert!(settled.ran_for_ms <= 5250);
            let calls = lock(&run.world.calls).clone();
            let ended = calls.iter().filter(|call| call[1] == "hang up");
            told = Some((
                settled.outcome,
                ended.map(|call| call[2].clone()).collect::<Vec<_>>(),
            ));
        });
        told.unwrap()
    };
    let waiting = Some(HashSet::from(["waiting".to_owned()]));
    let only_stray = vec![json!(["4100"])];
    assert_eq!(
        settle_with(None, false),
        (LiveRefusalOutcome::CouldNotAsk, Vec::new())
    );
    assert_eq!(
        settle_with(waiting.clone(), false),
        (LiveRefusalOutcome::EndedUnowned, only_stray.clone())
    );
    assert_eq!(
        settle_with(waiting, true),
        (LiveRefusalOutcome::HangupFailed, only_stray.clone())
    );

    // A record that names the terminal by now keeps it.
    run_in_order(async {
        let run = Run::new(Setting::default(), &Default::default(), Platform::Linux);
        run.world.answers.queue("snapshot", answer(&both), true);
        run.world.answers.queue("runCommand", answer(&done), false);
        let terminals = HangUp {
            host_id: HOST.to_owned(),
            project_id: "project-1".to_owned(),
            session_ids: HashSet::from(["stray".to_owned(), "waiting".to_owned()]),
            keep_session_ids: HashSet::from(["waiting".to_owned()]),
            wait: Duration::from_secs(1),
        };
        let refused = run.hosting.refusals.hang_up(terminals).await.unwrap_err();
        assert_eq!(
            refused.message(),
            "1 of this host's terminals are still running."
        );
        let calls = lock(&run.world.calls).clone();
        let ended = calls.iter().filter(|call| call[1] == "hang up");
        assert_eq!(
            ended.map(|call| call[2].clone()).collect::<Vec<_>>(),
            only_stray
        );
    });
}

/// The app holds a terminal that ended nothing when it was killed. It is ended for the task's next start when no session
/// uses it, and left alone when one does.
#[test]
fn a_terminal_that_was_let_go_of_makes_room_for_the_next_start() {
    let settle_with = |is_let_go: bool| {
        let mut told = None;
        run_in_order(async {
            let run = Run::new(Setting::default(), &Default::default(), Platform::Linux);
            let look = |is_alive: bool| {
                let session = json!({
                    "sessionId": TERMINAL, "taskId": "task-1", "projectId": "project-1", "pid": 4100,
                    "alive": is_alive, "exitCode": if is_alive { None } else { Some(129) },
                    "wirePtyId": null, "inAltScreen": false,
                });
                let snapshot = json!({
                    "ownerEpoch": 1, "daemonPid": 1, "daemonStartedAt": "", "sessions": [session],
                });
                Answer {
                    value: Some(snapshot),
                    throws: None,
                    code: None,
                }
            };
            {
                let mut state = lock(&run.world.state);
                state.is_terminal_alive = true;
                state.records = Some(HashSet::new());
                if is_let_go {
                    let terminal = LetGoTerminal {
                        kill_sent_at_ms: Some(0),
                        parked: false,
                    };
                    state.let_go.insert(TERMINAL.to_owned(), terminal);
                }
            }
            // The two looks of the settler and the one before the end. The next ones come after it.
            for _ in 0..3 {
                run.world.answers.queue("snapshot", look(true), !is_let_go);
            }
            if is_let_go {
                let done = json!({ "code": 0, "stdout": "", "stderr": "", "timedOut": false });
                let done = Answer {
                    value: Some(done),
                    throws: None,
                    code: None,
                };
                run.world.answers.queue("runCommand", done, false);
                run.world.answers.queue("snapshot", look(false), true);
            }
            let input = LiveRefusalInput {
                host_id: HOST.to_owned(),
                task_id: "task-1".to_owned(),
                project_id: "project-1".to_owned(),
                session_id: "session-new".to_owned(),
            };
            let (wait, poll) = (Duration::from_secs(5), Duration::from_millis(250));
            let settled = settle_live_refusal(&*run.hosting.refusals, &input, wait, poll).await;
            let calls = lock(&run.world.calls).clone();
            let ends = calls.into_iter().filter(|call| call[1] != "request");
            let ends = ends
                .filter(|call| ["hang up", "kill", "gone"].contains(&call[1].as_str().unwrap()));
            let ends: Vec<Value> = ends
                .map(|call| json!(call.as_array().unwrap()[1..]))
                .collect();
            told = Some((settled.outcome, settled.old_kill, ends));
        });
        told.unwrap()
    };
    let ended = vec![
        json!(["hang up", ["4100"]]),
        json!(["gone", HOST, TERMINAL, 129]),
    ];
    let long_ago = Some(OldKill::Over10Minutes);
    assert_eq!(
        settle_with(true),
        (LiveRefusalOutcome::EndedLetGo, long_ago, ended)
    );
    assert_eq!(
        settle_with(false),
        (LiveRefusalOutcome::StillLive, None, Vec::new())
    );
}

/// Sends one call, lets the host refuse it, and gives what went to the link and the words that came back.
async fn sent<T: Send + 'static>(world: &World, call: Later<Result<T>>) -> (Value, String) {
    let waiting = tokio::spawn(async move { call.await.map(drop) });
    settle_in_order().await;
    let told = lock(&world.calls).pop().unwrap();
    let error = waiting.await.unwrap().unwrap_err();
    (told[2].clone(), error.message().to_owned())
}

/// What the app asks of a host through its hosting is what it asks the service, which the recordings hold.
#[test]
fn what_is_asked_of_a_host_goes_to_that_host_as_it_was_asked() {
    run_in_order(async {
        let run = Run::new(Setting::default(), &Default::default(), Platform::Linux);
        let (hosting, world) = (run.hosting.clone(), run.world.clone());
        for method in [
            "hostInfo",
            "programInfo",
            "pathPresence",
            "readFile",
            "writeFiles",
            "runCommand",
            "retireIfIdle",
        ] {
            let refusal = Answer {
                value: None,
                throws: Some("the host said no".to_owned()),
                code: None,
            };
            world.answers.queue(method, refusal, true);
        }
        let service = hosting.service.clone();
        // Only a program that said its version is asked to retire.
        let said = Answer {
            value: Some(json!({
                "version": APP, "startedAt": "", "liveSessions": 0, "installedVersions": [],
            })),
            throws: None,
            code: None,
        };
        world.answers.queue("programInfo", said, false);
        service.program_info(HOST).await.unwrap();
        let updates = Updates {
            service: service.clone(),
            updating: HeldHosts::default(),
        };
        let paths = || vec!["/home/dev/a".to_owned(), "/home/dev/b".to_owned()];
        let file = || -> Vec<HostFileWrite> {
            serde_json::from_value(json!([{ "path": "/home/dev/a", "content": "text" }])).unwrap()
        };
        let command = || -> HostCommandRequest {
            serde_json::from_value(json!({ "file": "git", "args": ["status"], "timeoutMs": 5000 }))
                .unwrap()
        };

        let asked = sent(&world, AdminHosting::host_info(&*hosting, HOST)).await;
        let direct = service.clone();
        let direct: Later<Result<HostInfo>> = Box::pin(async move { direct.host_info(HOST).await });
        assert_eq!(asked, sent(&world, direct).await);
        assert_eq!(asked.0["method"], "hostInfo");
        assert_eq!(asked.1, "the host said no");

        let through = [
            (
                sent(&world, AdminHosting::program_info(&*hosting, HOST)).await,
                "programInfo",
            ),
            (
                sent(
                    &world,
                    AdminHosting::path_presence(&*hosting, HOST, paths()),
                )
                .await,
                "pathPresence",
            ),
            (
                sent(
                    &world,
                    AdminHosting::read_file(&*hosting, HOST, "/home/dev/a"),
                )
                .await,
                "readFile",
            ),
            (
                sent(&world, AdminHosting::write_files(&*hosting, HOST, file())).await,
                "writeFiles",
            ),
            (
                sent(
                    &world,
                    AdminHosting::run_command(&*hosting, HOST, command()),
                )
                .await,
                "runCommand",
            ),
            (
                sent(&world, updates.retire_if_idle(HOST, 4321)).await,
                "retireIfIdle",
            ),
        ];
        let direct = [
            sent(&world, program_info_of(&service, HOST)).await,
            sent(&world, service.path_presence(HOST, paths())).await,
            sent(&world, service.read_file(HOST, "/home/dev/a", None)).await,
            sent(&world, service.write_files(HOST, file(), None)).await,
            sent(&world, service.run_command(HOST, command())).await,
            sent(&world, service.retire_if_idle(HOST, 4321)).await,
        ];
        for ((asked, method), direct) in through.into_iter().zip(direct) {
            assert_eq!(asked.0["method"], method);
            assert_eq!(asked.0["hostId"], HOST);
            assert_eq!(asked, direct, "{method}");
        }
    });
}

/// A new installation gets an id of its own, which a host shows another installation that wants it.
#[test]
fn a_new_installation_names_itself_to_a_host_with_an_id_of_its_own() {
    run_in_order(async {
        let run = Run::new(Setting::default(), &Default::default(), Platform::Linux);
        tokio::spawn(run.hosting.connect_host(HOST));
        settle_in_order().await;
        let calls = lock(&run.world.calls).clone();
        let added = calls
            .iter()
            .find(|call| call[1] == "request" && call[2]["op"] == "addHost")
            .expect("the host is added");
        let id = added[2]["connection"]["installId"].as_str().unwrap();
        assert!(Uuid::parse_str(id).is_ok(), "{id}");
    });
}

struct NoPrograms;

impl ProgramStarter for NoPrograms {
    fn start(&self, start: ProgramStart) -> std::result::Result<RunningProgram, RemoteError> {
        panic!("nothing is started to find {}", start.program)
    }
}

/// On Windows the app takes the ssh of Windows, which reads Windows paths, over one that comes first on the PATH.
// runs-here: it only looks at a disk in memory, and nothing is started.
#[test]
fn takes_the_ssh_of_windows_when_it_is_there() {
    let folder = r"D:\Win\System32\OpenSSH";
    let files = ["ssh.exe", "ssh-keygen.exe"]
        .map(|name| (format!(r"{folder}\{name}"), String::new()))
        .into_iter()
        .collect();
    let disk: Arc<dyn Disk> = Arc::new(MemoryDisk::new(&files));
    let environment: ProgramEnv =
        Arc::new(|| indexmap::IndexMap::from([("systemroot".to_owned(), r"D:\Win".to_owned())]));
    let programs: Arc<dyn ProgramStarter> = Arc::new(NoPrograms);
    let found = |named: Option<&str>| {
        SshPrograms::of_this_computer(
            named.map(str::to_owned),
            Platform::Windows,
            &environment,
            &programs,
            &disk,
            r"D:\Temp".to_owned(),
        )
        .ssh_path
    };
    assert_eq!(found(None), format!(r"{folder}\ssh.exe"));
    assert_eq!(found(Some("my-ssh")), "my-ssh");
}

mod unreadable_row;
