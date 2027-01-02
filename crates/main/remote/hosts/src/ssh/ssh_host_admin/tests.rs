use std::collections::BTreeMap;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::{Case, load};
use kangentic_remote_link::link::ssh_run::SshRunResult;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::*;
use crate::disk::MemoryDisk;
use crate::hosting::host_status::DEFAULT_UNREACHABLE_AFTER;
use crate::ssh::ssh_setup::ProgramRun;
use crate::ssh::ssh_setup::tests::{
    PLATFORMS, Programs, Setting, env_shown, kind_of, place, unnamed,
};
use crate::testing::{Answer, Answers, describe_error, outcome_of, run_in_order, settle_in_order};

const START_MS: u64 = 1_000_000;

#[test]
fn folders() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "host-folders") {
        let (first, second): (String, String) = (case.argument(1), case.argument(2));
        match case.argument::<String>(0).as_str() {
            "resolve" => case.assert_result(&resolve_host_folder(&first, &second)),
            _ => case.assert_result(&parse_directory_listing(&first, &second)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Method {
    Version,
    Config,
    Probe,
    Make,
    Find,
    Remove,
    Icacls,
    Install,
    Prove,
    TakeOff,
    HostInfo,
    ProgramInfo,
    PathPresence,
    ReadFile,
    WriteFiles,
    RunCommand,
    Disconnect,
    Connect,
    RemoveProject,
    RemoveFolder,
    Suspend,
    Reveal,
    Mirror,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum AdminStep {
    Answer {
        method: Method,
        #[serde(flatten)]
        answer: Answer,
    },
    Hold {
        method: Method,
    },
    Unhold {
        method: Method,
    },
    Free,
    Call {
        method: String,
        #[serde(default)]
        args: Vec<Value>,
    },
    Refuse {
        call: String,
        path: String,
    },
    Set {
        live: Option<bool>,
        lost_restore: Option<bool>,
        failing: Option<Vec<String>>,
    },
    Status {
        host: String,
        state: SshHostConnectionState,
        detail: Option<String>,
    },
    Advance {
        ms: u64,
    },
}

#[derive(Deserialize)]
struct Step {
    #[serde(flatten)]
    step: AdminStep,
    #[serde(default)]
    together: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AdminSetting {
    hosts: Vec<Value>,
    projects: Vec<(String, String, String)>,
}

fn row(named: &Value) -> SshHost {
    let mut host = json!({
        "id": "00000001-0000-4000-8000-000000000000", "name": "Lab", "destination": "lab", "key_path": null,
        "key_created": false, "created_at": "2026-01-01T00:00:00.000Z", "removed_at": null, "reveal_pending": false,
    });
    for (name, value) in named.as_object().unwrap() {
        host[name] = value.clone();
    }
    serde_json::from_value(host).unwrap()
}

#[derive(Default)]
struct Now {
    live: bool,
    lost_restore: bool,
    failing: Vec<String>,
    /// Run once, as the host's terminals are looked for.
    meanwhile: Option<Box<dyn FnOnce() + Send>>,
}

struct World {
    calls: Mutex<Vec<Value>>,
    answers: Answers<Method>,
    hosts: Mutex<Vec<SshHost>>,
    made: Mutex<usize>,
    projects: Vec<Project>,
    now: Mutex<Now>,
    platform: Platform,
    status: HostStatusBook,
}

#[derive(Clone)]
struct Fake(Arc<World>);

impl Fake {
    fn note(&self, call: Value) {
        lock(&self.0.calls).push(call);
    }

    fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        method: Method,
        usual: Value,
    ) -> Later<Result<T>> {
        self.0.answers.ask(method, move || Ok(usual))
    }

    /// A look at the database, which can fail.
    fn read(&self, name: &str) -> Result<()> {
        if lock(&self.0.now)
            .failing
            .iter()
            .any(|failing| failing == name)
        {
            return Err(HostError::new(format!("database is locked: {name}")));
        }
        Ok(())
    }

    fn change<T>(&self, call: Value, change: impl FnOnce(&mut SshHost) -> T) -> Result<Option<T>> {
        let text = |index: usize| call[index].as_str().unwrap().to_owned();
        let (name, host_id) = (text(0), text(1));
        self.note(call);
        self.read(&name)?;
        let mut hosts = lock(&self.0.hosts);
        Ok(hosts.iter_mut().find(|host| host.id == host_id).map(change))
    }

    fn hosts(&self, removed: bool) -> Vec<SshHost> {
        let hosts = lock(&self.0.hosts);
        let wanted = hosts
            .iter()
            .filter(|host| host.removed_at.is_some() == removed);
        wanted.cloned().collect()
    }
}

impl HostRows for Fake {
    fn list(&self) -> Result<Vec<SshHost>> {
        self.read("list").map(|()| self.hosts(false))
    }

    fn list_removed(&self) -> Result<Vec<SshHost>> {
        self.read("listRemoved").map(|()| self.hosts(true))
    }

    fn get_by_id(&self, host_id: &str) -> Result<Option<SshHost>> {
        self.read("getById")?;
        let hosts = lock(&self.0.hosts);
        Ok(hosts.iter().find(|host| host.id == host_id).cloned())
    }

    fn create(&self, name: &str, destination: &str) -> Result<SshHost> {
        self.note(json!(["create", name, destination]));
        self.read("create")?;
        let mut made = lock(&self.0.made);
        *made += 1;
        let id = format!("0000000{made}-0000-4000-8000-000000000000");
        let host = row(&json!({ "id": id, "name": name, "destination": destination }));
        lock(&self.0.hosts).push(host.clone());
        Ok(host)
    }

    fn mark_removed(&self, host_id: &str) -> Result<()> {
        self.change(json!(["markRemoved", host_id]), |host| {
            host.removed_at = Some("2026-01-02T00:00:00.000Z".to_owned());
            host.key_path = None;
            host.key_created = false;
        })
        .map(|_| ())
    }

    fn restore(&self, host_id: &str, name: &str) -> Result<Option<SshHost>> {
        let lost = lock(&self.0.now).lost_restore;
        let restored = self.change(json!(["restore", host_id, name]), |host| {
            if lost {
                return None;
            }
            host.removed_at = None;
            name.clone_into(&mut host.name);
            Some(host.clone())
        });
        Ok(restored?.flatten())
    }

    fn set_key(&self, host_id: &str, key_path: Option<&str>, key_created: bool) -> Result<()> {
        self.change(json!(["setKey", host_id, key_path, key_created]), |host| {
            host.key_path = key_path.map(str::to_owned);
            host.key_created = key_created;
        })
        .map(|_| ())
    }

    fn rename(&self, host_id: &str, name: &str) -> Result<()> {
        let rename = |host: &mut SshHost| name.clone_into(&mut host.name);
        self.change(json!(["rename", host_id, name]), rename)
            .map(|_| ())
    }

    fn set_destination(&self, host_id: &str, destination: &str) -> Result<()> {
        let change = |host: &mut SshHost| destination.clone_into(&mut host.destination);
        self.change(json!(["setDestination", host_id, destination]), change)
            .map(|_| ())
    }

    fn delete(&self, host_id: &str) -> Result<()> {
        self.change(json!(["delete", host_id]), |_| ())?;
        lock(&self.0.hosts).retain(|host| host.id != host_id);
        Ok(())
    }
}

impl AdminHosting for Fake {
    fn host_info(&self, host_id: &str) -> Later<Result<HostInfo>> {
        self.note(json!(["hostInfo", host_id]));
        let usual = json!({ "home": "/home/dev", "shellPath": "/bin/bash", "shellName": "bash" });
        self.ask(Method::HostInfo, usual)
    }

    fn program_info(&self, host_id: &str) -> Later<Result<HostProgramInfo>> {
        self.note(json!(["programInfo", host_id]));
        let usual = json!({
            "version": "0.53.0", "startedAt": "2026-01-01T08:00:00.000Z", "liveSessions": 3,
            "installedVersions": ["0.52.0", "0.53.0"],
        });
        self.ask(Method::ProgramInfo, usual)
    }

    fn path_presence(&self, host_id: &str, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        self.note(json!(["pathPresence", host_id, paths]));
        self.ask(Method::PathPresence, json!(vec!["present"; paths.len()]))
    }

    fn read_file(&self, host_id: &str, path: &str) -> Later<Result<ReadFileResult>> {
        self.note(json!(["readFile", host_id, path]));
        self.ask(
            Method::ReadFile,
            json!({ "exists": false, "content": null }),
        )
    }

    fn write_files(
        &self,
        host_id: &str,
        files: Vec<HostFileWrite>,
    ) -> Later<Result<HostWriteResult>> {
        self.note(json!(["writeFiles", host_id, files]));
        self.ask(Method::WriteFiles, json!({ "written": 1 }))
    }

    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>> {
        self.note(json!(["runCommand", host_id, request]));
        let usual = json!({ "code": 0, "stdout": "", "stderr": "", "timedOut": false });
        self.ask(Method::RunCommand, usual)
    }

    fn disconnect(&self, host_id: &str) -> Later<Result<()>> {
        self.note(json!(["disconnect", host_id]));
        self.ask(Method::Disconnect, Value::Null)
    }

    fn connect_host(&self, host_id: &str) -> Later<()> {
        self.note(json!(["connect", host_id]));
        let (status, host_id) = (self.0.status.clone(), host_id.to_owned());
        status.set(&host_id, SshHostConnectionState::Connecting, None);
        let connected = self.ask::<Option<String>>(Method::Connect, Value::Null);
        Box::pin(async move {
            if let Some(failed) = connected.await.unwrap() {
                status.set(&host_id, SshHostConnectionState::Unreachable, Some(&failed));
            }
        })
    }

    fn expect_first_connect(&self, host_id: &str) {
        self.note(json!(["expectFirstConnect", host_id]));
    }

    fn hold_starts(&self, host_id: &str) -> Release {
        self.note(json!(["hold", host_id]));
        let (fake, host_id) = (self.clone(), host_id.to_owned());
        Box::new(move || fake.note(json!(["release", host_id])))
    }
}

impl AdminProjects for Fake {
    fn list_on_host(&self, host_id: &str) -> Result<Vec<Project>> {
        self.read("listOnHost")?;
        let is_there = |project: &&Project| {
            let remote = project.remote.as_ref().and_then(Option::as_ref);
            remote.is_some_and(|remote| remote.host_id == host_id)
        };
        Ok(self.0.projects.iter().filter(is_there).cloned().collect())
    }

    fn remove_project(&self, project: &Project) -> Later<Result<RemoveProjectFolder>> {
        self.note(json!(["removeProject", project.id]));
        let removed = self.ask::<()>(Method::RemoveProject, Value::Null);
        let (fake, id) = (self.clone(), project.id.clone());
        Box::pin(async move {
            removed.await?;
            let remove_folder: RemoveProjectFolder = Box::new(move || {
                fake.note(json!(["removeFolder", id]));
                fake.ask(Method::RemoveFolder, Value::Null)
            });
            Ok(remove_folder)
        })
    }

    fn suspend_project_sessions(&self, project: &Project) -> Later<Result<()>> {
        self.note(json!(["suspend", project.id]));
        self.ask(Method::Suspend, Value::Null)
    }

    fn hide_project(&self, project: &Project) -> Result<()> {
        self.note(json!(["hide", project.id]));
        self.read("hide")
    }

    fn has_live_sessions(&self, _host_id: &str) -> Result<bool> {
        self.read("hasLiveSessions")?;
        let meanwhile = lock(&self.0.now).meanwhile.take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        Ok(lock(&self.0.now).live)
    }

    fn reveal_projects(&self, host_id: &str) -> Later<Result<()>> {
        self.note(json!(["reveal", host_id]));
        self.ask(Method::Reveal, Value::Null)
    }

    fn projects_changed(&self) {
        self.note(json!("projectsChanged"));
    }

    fn new_shell_folder(&self) -> String {
        let root = place(self.0.platform, "remote-projects");
        self.0.platform.join(&[&root, "new-shell"])
    }

    fn remove_home_mirror(&self, host_id: &str) -> Later<Result<()>> {
        self.note(json!(["mirror", host_id]));
        self.ask(Method::Mirror, Value::Null)
    }
}

impl Reporter for Fake {
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        assert_eq!((source, ran_for), (ReportSource::Host, None));
        self.note(json!({ "report": [describe_error(error), { "tags": { "stage": stage } }] }));
        false
    }
}

fn input_output(call: &str) -> HostError {
    let mut error = HostError::new(format!("EIO: i/o error, {call}"));
    error.error.code = Some("EIO".to_owned());
    error
}

struct Rig {
    fake: Fake,
    disk: Arc<MemoryDisk>,
    /// The renames and the removals of a project's folder that fail. `inside <folder>` names an entry in it.
    refused: Arc<Mutex<HashSet<String>>>,
    admin: Arc<SshHostAdmin>,
}

fn rig(setting: &AdminSetting, files: &BTreeMap<String, String>, platform: Platform) -> Rig {
    let disk = Arc::new(MemoryDisk::new(files));
    let started = Instant::now();
    let clock = Arc::new(move || START_MS + u64::try_from(started.elapsed().as_millis()).unwrap());
    let project = |(id, host_id, path): &(String, String, String)| {
        let project = json!({
            "id": id, "name": format!("Project {id}"), "path": path, "github_url": null, "default_agent": "claude",
            "default_model": null, "default_effort": null, "group_id": null, "position": 0,
            "remote": { "hostId": host_id, "path": "/home/dev/api" }, "last_opened": "", "created_at": "",
        });
        serde_json::from_value(project).unwrap()
    };
    let fake = Fake(Arc::new(World {
        calls: Mutex::default(),
        answers: Answers::default(),
        hosts: Mutex::new(setting.hosts.iter().map(row).collect()),
        made: Mutex::new(setting.hosts.len()),
        projects: setting.projects.iter().map(project).collect(),
        now: Mutex::default(),
        platform,
        status: HostStatusBook::new(clock, DEFAULT_UNREACHABLE_AFTER, Arc::new(|_| {})),
    }));
    let programs = Arc::new(Programs {
        setting: Setting::default(),
        disk: disk.clone(),
        calls: Mutex::default(),
    });
    let runs = fake.clone();
    let run = move |run: ProgramRun| -> Later<Result<SshRunResult>> {
        let last = run.args.last().unwrap();
        let kind = match last.as_str() {
            "true" => "prove",
            last if last.contains("grep -vxF") => "takeOff",
            _ => kind_of(&run.program, &run.args),
        };
        let timeout = u64::try_from(run.timeout.as_millis()).unwrap();
        runs.note(json!([
            kind,
            run.program,
            run.args,
            timeout,
            env_shown(&run.env)
        ]));
        let programs = programs.clone();
        let method = serde_json::from_value(json!(kind)).unwrap();
        let answer = runs.0.answers.ask::<Value>(method, move || {
            let result = match kind {
                "prove" | "takeOff" => SshRunResult {
                    code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                },
                kind => programs.answer(kind, &run.args),
            };
            Ok(json!({ "code": result.code, "stdout": result.stdout, "stderr": result.stderr }))
        });
        Box::pin(async move {
            let answer = answer.await?;
            let text = |name: &str| answer[name].as_str().unwrap().to_owned();
            Ok(SshRunResult {
                code: answer["code"].as_i64(),
                stdout: text("stdout"),
                stderr: text("stderr"),
            })
        })
    };
    let environment = [("CHROME_CRASHPAD_PIPE_NAME", "pipe"), ("KEPT", "yes")];
    let environment = environment.map(|(name, value)| (name.to_owned(), value.to_owned()));
    let setup = SshSetup {
        ssh_path: "ssh".to_owned(),
        ssh_keygen_path: "ssh-keygen".to_owned(),
        ssh_options: vec!["-F".to_owned(), "x".to_owned()],
        run: Arc::new(run),
        disk: disk.clone(),
        environment: Arc::new(move || environment.clone().into()),
        user_name: Arc::new(|| Ok("dev".to_owned())),
        config_directory: place(platform, "config"),
        temporary_directory: place(platform, "tmp"),
        home_directory: place(platform, "home"),
        platform,
    };
    let refused = Arc::new(Mutex::new(HashSet::new()));
    let (renames, moved) = (refused.clone(), disk.clone());
    let (removals, removed) = (refused.clone(), disk.clone());
    let notes = fake.clone();
    let admin = SshHostAdmin::new(SshHostAdminDeps {
        rows: Arc::new(fake.clone()),
        hosting: Arc::new(fake.clone()),
        status: fake.0.status.clone(),
        projects: Arc::new(fake.clone()),
        setup,
        rename_folder: Arc::new(move |from, to| {
            let renamed = if lock(&renames).contains(&format!("rename {from}")) {
                Err(input_output("rename"))
            } else {
                moved
                    .rename(from, to)
                    .map_err(|error| HostError::rename(&error, from, to))
            };
            Box::pin(std::future::ready(renamed))
        }),
        remove_folder: Arc::new(move |folder| {
            let is_refused = lock(&removals).contains(&format!("unlink {folder}"));
            let removed = if is_refused {
                Err(ShellFolderStays {
                    error: input_output("unlink"),
                    blocked_path: lock(&removals)
                        .contains(&format!("inside {folder}"))
                        .then(|| format!("{folder}/.kangentic/locked")),
                })
            } else {
                removed.remove_tree(folder).unwrap();
                Ok(())
            };
            Box::pin(std::future::ready(removed))
        }),
        remote_projects_root: place(platform, "remote-projects"),
        app_version: Some("0.54.0".to_owned()),
        reporter: Arc::new(fake.clone()),
        log: Arc::new(move |line| notes.note(json!({ "log": line }))),
    });
    Rig {
        fake,
        disk,
        refused,
        admin: Arc::new(admin),
    }
}

async fn call(admin: Arc<SshHostAdmin>, method: String, args: Vec<Value>) -> Value {
    fn given<T: DeserializeOwned>(args: &[Value], index: usize) -> T {
        serde_json::from_value(args.get(index).cloned().unwrap_or_default()).unwrap()
    }
    let text = |index: usize| args[index].as_str().unwrap();
    let outcome = match method.as_str() {
        "detect" => {
            let refresh = given::<Option<bool>>(&args, 0).unwrap_or_default();
            outcome_of(&Ok(admin.detect_client(refresh).await))
        }
        "list" => outcome_of(&admin.list_hosts()),
        "checkKey" => outcome_of(&admin.check_key_file(text(0)).await),
        "configHosts" => outcome_of(&Ok(admin.list_config_hosts().await)),
        "probe" => outcome_of(&admin.probe_host_key(text(0)).await),
        "add" => outcome_of(&admin.add_host(&given(&args, 0)).await),
        "update" => outcome_of(&admin.update_host(text(0), &given(&args, 1)).await),
        "reconnect" => outcome_of(&admin.reconnect_host(text(0)).await),
        "program" => outcome_of(&admin.host_program(text(0)).await),
        "probeChanged" => outcome_of(&admin.probe_changed_host_key(text(0)).await),
        "trustNew" => outcome_of(&admin.trust_new_host_key(text(0), text(1)).await),
        "remove" => outcome_of(&admin.remove_host(text(0)).await),
        "clear" => outcome_of(&admin.clear_host_data(text(0)).await),
        "probeFolder" => outcome_of(&admin.probe_remote_folder(text(0), text(1)).await),
        "listFolders" => outcome_of(&admin.list_directories(text(0), text(1)).await),
        "prepare" => outcome_of(&admin.prepare_remote_project(given(&args, 0)).await),
        "removeShell" => outcome_of(&Ok(admin.remove_shell_folder(text(0)).await)),
        other => panic!("no such method: {other}"),
    };
    json!([method, outcome])
}

async fn replay(case: &Case, platform: Platform) {
    let setting: AdminSetting = case.argument(0);
    let steps: Vec<Step> = case.argument(1);
    let rig = rig(&setting, case.files(), platform);
    let (fake, answers) = (&rig.fake, &rig.fake.0.answers);
    let outcomes = Arc::new(Mutex::new(Vec::new()));
    for Step { step, together } in steps {
        match step {
            AdminStep::Answer { method, answer } => answers.queue(method, answer, false),
            AdminStep::Hold { method } => answers.hold(method),
            AdminStep::Unhold { method } => answers.unhold(method),
            AdminStep::Free => answers.free(),
            AdminStep::Call { method, args } => {
                let ended = outcomes.clone();
                let called = crate::begin(call(rig.admin.clone(), method, args));
                tokio::spawn(async move {
                    let outcome = called.await;
                    lock(&ended).push(outcome);
                });
            }
            AdminStep::Refuse { call, path } => match call.as_str() {
                "access" => rig.disk.refuse("access", &path),
                "rm" => rig.disk.refuse("rm", &path),
                call => {
                    lock(&rig.refused).insert(format!("{call} {path}"));
                }
            },
            AdminStep::Set {
                live,
                lost_restore,
                failing,
            } => {
                let mut now = lock(&fake.0.now);
                now.live = live.unwrap_or(now.live);
                now.lost_restore = lost_restore.unwrap_or(now.lost_restore);
                if let Some(failing) = failing {
                    now.failing = failing;
                }
            }
            AdminStep::Status {
                host,
                state,
                detail,
            } => {
                fake.0.status.set(&host, state, detail.as_deref());
            }
            AdminStep::Advance { ms } => tokio::time::advance(Duration::from_millis(ms)).await,
        }
        if !together {
            settle_in_order().await;
        }
    }
    let told = json!({
        "outcomes": *lock(&outcomes), "calls": *lock(&fake.0.calls), "hosts": *lock(&fake.0.hosts),
    });
    fake.0.status.dispose();
    case.assert_returns(&unnamed(told.as_object().unwrap()));
    case.assert_files(&rig.disk.left());
}

// runs-here: the programs are fakes and the files are in memory.
#[test]
fn does_what_the_original_does() {
    for (name, platform) in PLATFORMS {
        for case in load(env!("CARGO_MANIFEST_DIR"), &format!("host-admin-{name}")) {
            run_in_order(replay(&case, platform));
        }
    }
}

/// The user hears of the one entry that keeps it, and not only of the whole folder.
#[test]
fn names_the_entry_inside_a_shell_folder_that_the_removal_stopped_at() {
    run_in_order(async {
        let setting = AdminSetting::default();
        let rig = rig(&setting, &BTreeMap::new(), Platform::Linux);
        let shell = format!("{}/shell-a", place(Platform::Linux, "remote-projects"));
        lock(&rig.refused).extend([format!("unlink {shell}"), format!("inside {shell}")]);
        let left = rig.admin.remove_shell_folder(&shell).await.unwrap();
        assert_eq!(left.path, shell);
        assert_eq!(
            left.blocked_path,
            Some(format!("{shell}/.kangentic/locked"))
        );
        rig.fake.0.status.dispose();
    });
}

/// Two saves at once could else each trust the new address's key and write their own row.
#[test]
fn an_address_that_another_save_takes_meanwhile_is_not_changed_to() {
    run_in_order(async {
        let setting = AdminSetting {
            hosts: vec![json!({})],
            ..AdminSetting::default()
        };
        let rig = rig(&setting, &BTreeMap::new(), Platform::Linux);
        let admin = rig.admin.clone();
        lock(&rig.fake.0.now).meanwhile = Some(Box::new(move || {
            lock(&admin.adding).insert(address_key_of("other"));
        }));
        let input = serde_json::from_value(json!({
            "name": "Lab", "destination": "other", "expectedFingerprint": "SHA256:abc",
        }))
        .unwrap();
        let id = "00000001-0000-4000-8000-000000000000";
        let refused = rig.admin.update_host(id, &input).await.unwrap_err();
        assert_eq!(refused.message(), being_added("other").message());
        assert_eq!(lock(&rig.fake.0.hosts)[0].destination, "lab");
        rig.fake.0.status.dispose();
    });
}
