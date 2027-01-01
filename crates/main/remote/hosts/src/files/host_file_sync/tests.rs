use super::*;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::load;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, HostWriteResult, JsonPatchRequest, JsonPatchResult,
    ReadFileResult, RemoveFilesResult,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use tokio::sync::oneshot;

use crate::disk::MemoryDisk;
use crate::files::host_files::FilesOfPlace;
use crate::files::host_transfer::HostCommandAccess;
use crate::testing::{describe_error, outcome_of, run_in_order, settle_in_order};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
enum HostMethod {
    Read,
    Write,
    Remove,
    Presence,
}

#[derive(Clone, Deserialize)]
struct Failure {
    method: HostMethod,
    path: String,
    message: String,
    code: Option<String>,
    #[serde(default)]
    refusal: bool,
}

#[derive(Clone, Deserialize)]
struct AfterRead {
    path: String,
    text: String,
    #[serde(default)]
    every: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Declared {
    home: Vec<String>,
    project: Vec<String>,
    private: Vec<String>,
}

impl Declared {
    /// An adapter's declaration is part of the program, so a test's stays for good.
    fn kept(&self) -> RemoteFileDeclaration {
        let keep = |paths: &[String]| -> &'static [&'static str] {
            let paths = paths.iter().map(|path| &*path.clone().leak());
            paths.collect::<Vec<_>>().leak()
        };
        RemoteFileDeclaration {
            home: keep(&self.home),
            project: keep(&self.project),
            private: keep(&self.private),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    #[serde(rename = "as")]
    name: String,
    from: Option<String>,
    host: Option<String>,
    #[serde(default)]
    no_files: bool,
    #[serde(flatten)]
    declared: Declared,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum SyncStep {
    Host {
        path: String,
        text: Option<String>,
        times: Option<usize>,
        #[serde(default)]
        unreadable: bool,
    },
    Here {
        path: String,
        text: Option<String>,
    },
    Pull(Pull),
    Push {
        #[serde(rename = "as")]
        name: String,
        of: String,
        #[serde(default)]
        skip: bool,
    },
    Spawn {
        #[serde(rename = "as")]
        name: String,
        of: Option<String>,
        session: String,
    },
    GiveUp {
        of: String,
    },
    Remember {
        of: String,
        session: String,
    },
    Release {
        #[serde(rename = "as")]
        name: String,
        session: String,
    },
    AfterRead(AfterRead),
    Fail(Failure),
    Hold {
        method: HostMethod,
    },
    Unhold {
        method: HostMethod,
    },
    Free,
    Advance {
        ms: u64,
    },
}

#[derive(Deserialize)]
struct Step {
    #[serde(flatten)]
    step: SyncStep,
    /// The next step follows at once.
    #[serde(default)]
    together: bool,
}

/// What every host holds, by `<host id> <path>`. `None` is a file nobody can read.
#[derive(Default)]
struct Hosts {
    held: BTreeMap<String, Option<String>>,
    modes: BTreeMap<String, u32>,
    git_folders: Vec<String>,
    after_reads: Vec<AfterRead>,
    failures: Vec<Failure>,
    holding: HashSet<HostMethod>,
    gates: VecDeque<oneshot::Sender<()>>,
    calls: Vec<Value>,
}

type SharedHosts = Arc<Mutex<Hosts>>;

struct FakeFiles {
    host_id: String,
    hosts: SharedHosts,
}

impl FakeFiles {
    /// Notes the call, waits while such calls are held, fails when it has to, and then does the work.
    fn call<T: Send + 'static>(
        &self,
        method: HostMethod,
        name: &str,
        paths: Vec<String>,
        detail: &Value,
        work: impl FnOnce(&mut Hosts) -> T + Send + 'static,
    ) -> Later<Result<T>> {
        let hosts = self.hosts.clone();
        let gate = {
            let mut hosts = lock(&hosts);
            hosts.calls.push(json!([name, self.host_id, detail]));
            hosts.holding.contains(&method).then(|| {
                let (open, gate) = oneshot::channel();
                hosts.gates.push_back(open);
                gate
            })
        };
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.await.unwrap();
            }
            let mut hosts = lock(&hosts);
            let is_this =
                |failure: &Failure| failure.method == method && paths.contains(&failure.path);
            if let Some(index) = hosts.failures.iter().position(is_this) {
                let failure = hosts.failures.remove(index);
                let mut error = if failure.refusal {
                    HostError::refusal(failure.message)
                } else {
                    HostError::new(failure.message)
                };
                error.error.code = failure.code;
                return Err(error);
            }
            Ok(work(&mut hosts))
        })
    }

    fn key(&self, path: &str) -> String {
        format!("{} {path}", self.host_id)
    }
}

impl HostCommandAccess for FakeFiles {
    fn run_command(&self, _request: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        panic!("no test asks this")
    }
}

impl HostFiles for FakeFiles {
    fn read_file(&self, host_path: &str) -> Later<Result<ReadFileResult>> {
        let (path, key) = (host_path.to_owned(), self.key(host_path));
        let paths = vec![path.clone()];
        self.call(
            HostMethod::Read,
            "read",
            paths,
            &json!(host_path),
            move |hosts| {
                let held = hosts.held.get(&key).cloned();
                if let Some(index) = hosts.after_reads.iter().position(|read| read.path == path) {
                    let after = hosts.after_reads[index].clone();
                    hosts.held.insert(key, Some(after.text));
                    if !after.every {
                        hosts.after_reads.remove(index);
                    }
                }
                ReadFileResult {
                    exists: held.is_some(),
                    content: held.flatten(),
                }
            },
        )
    }

    fn json_patch(&self, _request: &JsonPatchRequest) -> Later<Result<JsonPatchResult>> {
        panic!("no test asks this")
    }

    fn write_files(&self, files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>> {
        let detail = json!(files);
        let paths = files.iter().map(|file| file.path.clone()).collect();
        let host_id = self.host_id.clone();
        self.call(HostMethod::Write, "write", paths, &detail, move |hosts| {
            let key = |file: &HostFileWrite| format!("{host_id} {}", file.path);
            let (mut written, mut conflicts) = (0, Vec::new());
            for file in files {
                let content = hosts.held.get(&key(&file)).cloned().flatten();
                if file
                    .expect
                    .as_ref()
                    .is_some_and(|expect| *expect != content)
                {
                    conflicts.push(file.path);
                    continue;
                }
                hosts.held.insert(key(&file), Some(file.content));
                hosts.modes.insert(file.path, file.mode.unwrap());
                written += 1;
            }
            HostWriteResult {
                written,
                conflicts: (!conflicts.is_empty()).then_some(conflicts),
            }
        })
    }

    fn remove_files_as(
        &self,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        let detail = json!([paths, expect]);
        let host_id = self.host_id.clone();
        self.call(
            HostMethod::Remove,
            "remove",
            paths.clone(),
            &detail,
            move |hosts| {
                let (mut removed, mut conflicts) = (0, Vec::new());
                for path in paths {
                    let key = format!("{host_id} {path}");
                    let content = hosts.held.get(&key).cloned().flatten();
                    let expected = expect.as_ref().and_then(|expect| expect.get(&path));
                    if expected.is_some() && expected != content.as_ref() {
                        conflicts.push(path);
                        continue;
                    }
                    hosts.held.remove(&key);
                    removed += 1;
                }
                RemoveFilesResult {
                    removed,
                    conflicts: (!conflicts.is_empty()).then_some(conflicts),
                }
            },
        )
    }

    fn presence_of(&self, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        let detail = json!(paths);
        self.call(
            HostMethod::Presence,
            "presence",
            paths.clone(),
            &detail,
            move |hosts| {
                let presence = |path: &String| {
                    if hosts.git_folders.contains(path) {
                        PathPresence::Present
                    } else {
                        PathPresence::Absent
                    }
                };
                paths.iter().map(presence).collect()
            },
        )
    }
}

type Told = Arc<Mutex<Vec<Value>>>;

struct TellReports(Told);

impl Reporter for TellReports {
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        assert_eq!((source, ran_for), (ReportSource::Host, None));
        let report = json!([describe_error(error), { "tags": { "stage": stage } }]);
        lock(&self.0).push(json!({ "report": report }));
        false
    }
}

#[derive(Deserialize)]
struct Folders {
    project: String,
    mirror: String,
}

struct Run {
    folders: Folders,
    platform: Platform,
    hosts: SharedHosts,
    disk: Arc<MemoryDisk>,
    now: Arc<AtomicU64>,
    told: Told,
    answers: Told,
    syncs: HostFileSyncs,
    pulled: Arc<Mutex<HashMap<String, HostFileSync>>>,
}

impl Run {
    fn new(folders: Folders, git_folders: Vec<String>, platform: Platform) -> Self {
        let hosts = SharedHosts::new(Mutex::new(Hosts {
            git_folders,
            ..Hosts::default()
        }));
        let (disk, told) = (Arc::new(MemoryDisk::default()), Told::default());
        let now = Arc::new(AtomicU64::new(1_000_000));
        let (of_hosts, lines, clock) = (hosts.clone(), told.clone(), now.clone());
        let syncs = HostFileSyncs::new(HostFileSyncDeps {
            files: Arc::new(move |host_id| {
                Arc::new(FakeFiles {
                    host_id: host_id.to_owned(),
                    hosts: of_hosts.clone(),
                })
            }),
            disk: disk.clone(),
            platform,
            clock: Arc::new(move || clock.load(Ordering::Relaxed)),
            log: Arc::new(move |line| lock(&lines).push(json!({ "log": line }))),
            reporter: Arc::new(TellReports(told.clone())),
        });
        Self {
            folders,
            platform,
            hosts,
            disk,
            now,
            told,
            answers: Told::default(),
            syncs,
            pulled: Arc::default(),
        }
    }

    fn here(&self, path: &str) -> String {
        let parts: Vec<&str> = std::iter::once(self.folders.project.as_str())
            .chain(path.split('/'))
            .collect();
        self.platform.join(&parts)
    }

    fn sync(&self, name: &str) -> HostFileSync {
        lock(&self.pulled)[name].clone()
    }

    fn answer(&self, name: String, work: impl Future<Output = Result<Value>> + Send + 'static) {
        let answers = self.answers.clone();
        tokio::spawn(async move {
            let outcome = outcome_of(&work.await);
            lock(&answers).push(json!([name, outcome]));
        });
    }

    fn pull(&self, pull: Pull) {
        let host_id = pull.host.unwrap_or_else(|| "host-1".to_owned());
        let files = FilesOfPlace::of((self.syncs.0.deps.files)(&host_id));
        let place = SshCliPlace {
            host_id,
            home: "/home/dev".to_owned(),
            shell_name: "bash".to_owned(),
            local_home: self.folders.mirror.clone(),
            roots: vec![SshRoot {
                local: self.folders.project.clone(),
                host: "/home/dev/app/".to_owned(),
            }],
            linux_cli_path: None,
            files: (!pull.no_files).then_some(files),
        };
        let from = pull.from.map(|from| self.here(&from));
        let directory = from.as_deref().unwrap_or(&self.folders.project);
        let pulling = self.syncs.pull(&pull.declared.kept(), directory, &place);
        let (pulled, name) = (self.pulled.clone(), pull.name.clone());
        self.answer(pull.name, async move {
            let sync = pulling.await?;
            lock(&pulled).insert(name, sync);
            Ok("pulled".into())
        });
    }

    fn step(&self, step: SyncStep) {
        match step {
            SyncStep::Host {
                path,
                text,
                times,
                unreadable,
            } => {
                let key = if path.contains(' ') {
                    path
                } else {
                    format!("host-1 {path}")
                };
                let mut hosts = lock(&self.hosts);
                if text.is_none() && !unreadable {
                    hosts.held.remove(&key);
                } else {
                    let text = text.map(|text| text.repeat(times.unwrap_or(1)));
                    hosts.held.insert(key, text);
                }
            }
            SyncStep::Here { path, text: None } => {
                let _ = self.disk.remove_file(&self.here(&path));
            }
            SyncStep::Here {
                path,
                text: Some(text),
            } => {
                let path = self.here(&path);
                self.disk
                    .create_directories(&self.platform.dirname(&path))
                    .unwrap();
                self.disk.write(&path, text.as_bytes()).unwrap();
            }
            SyncStep::Pull(pull) => self.pull(pull),
            SyncStep::Push { name, of, skip } => {
                let on_conflict = if skip {
                    OnConflict::Skip
                } else {
                    OnConflict::Throw
                };
                let pushing = self.sync(&of).push(on_conflict);
                self.answer(name, async move { pushing.await.map(|()| Value::Null) });
            }
            SyncStep::Spawn { name, of, session } => {
                let (syncs, told) = (self.syncs.clone(), self.told.clone());
                let sync = of.map(|of| self.sync(&of));
                self.answer(name, async move {
                    let failed = || lock(&told).push(json!({ "failed": session }));
                    let pushed = syncs.push_for_spawn(sync.as_ref(), &session, failed);
                    pushed.await.map(|()| Value::Null)
                });
            }
            SyncStep::GiveUp { of } => self.sync(&of).abandon(),
            SyncStep::Remember { of, session } => self.syncs.remember(&session, self.sync(&of)),
            SyncStep::Release { name, session } => {
                let releasing = self.syncs.settle(&session);
                self.answer(name, async move {
                    releasing.await;
                    Ok(Value::Null)
                });
            }
            SyncStep::AfterRead(read) => lock(&self.hosts).after_reads.push(read),
            SyncStep::Fail(failure) => lock(&self.hosts).failures.push(failure),
            SyncStep::Hold { method } => {
                lock(&self.hosts).holding.insert(method);
            }
            SyncStep::Unhold { method } => {
                lock(&self.hosts).holding.remove(&method);
            }
            SyncStep::Free => lock(&self.hosts)
                .gates
                .pop_front()
                .unwrap()
                .send(())
                .unwrap(),
            SyncStep::Advance { ms } => {
                self.now.fetch_add(ms, Ordering::Relaxed);
            }
        }
    }

    fn result(&self) -> Value {
        let hosts = lock(&self.hosts);
        let text = |text: &Option<String>| match text {
            Some(text) if text.encode_utf16().count() > 500 => {
                json!(format!("{} long", text.encode_utf16().count()))
            }
            text => json!(text),
        };
        let held: IndexMap<_, _> = hosts
            .held
            .iter()
            .map(|(path, held)| (path, text(held)))
            .collect();
        let modes: Vec<_> = hosts.modes.iter().collect();
        json!({
            "answers": *lock(&self.answers), "calls": hosts.calls, "told": *lock(&self.told),
            "host": held, "modes": modes,
        })
    }
}

fn runs_as_the_original_does(fixture: &str, platform: Platform) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        run_in_order(async {
            let run = Run::new(case.argument(0), case.argument(1), platform);
            for Step { step, together } in case.argument::<Vec<Step>>(2) {
                run.step(step);
                if !together {
                    settle_in_order().await;
                }
            }
            case.assert_returns(&run.result());
            case.assert_files(&run.disk.left());
        });
    }
}

#[test]
fn keeps_a_hosts_files_in_step_from_linux() {
    runs_as_the_original_does("host-file-sync-linux", Platform::Linux);
}

#[test]
fn keeps_a_hosts_files_in_step_from_windows() {
    runs_as_the_original_does("host-file-sync-win32", Platform::Windows);
}

/// Another mode is what a local file of a secret gets, which the recordings cannot see.
#[test]
fn a_file_with_a_secret_is_its_owners_only() {
    run_in_order(async {
        let folders = Folders {
            project: "/data/shell".to_owned(),
            mirror: "/data/mirror".to_owned(),
        };
        let run = Run::new(folders, Vec::new(), Platform::Linux);
        for path in [
            "/home/dev/.agent.json",
            "/home/dev/app/open.json",
            "/home/dev/app/secret.json",
        ] {
            let held = Some("{}".to_owned());
            lock(&run.hosts).held.insert(format!("host-1 {path}"), held);
        }
        run.pull(Pull {
            name: "a".to_owned(),
            from: None,
            host: None,
            no_files: false,
            declared: Declared {
                home: vec![".agent.json".to_owned()],
                project: vec!["open.json".to_owned(), "secret.json".to_owned()],
                private: vec!["secret.json".to_owned()],
            },
        });
        settle_in_order().await;
        assert_eq!(run.disk.mode_of("/data/mirror/.agent.json"), Some(0o600));
        assert_eq!(run.disk.mode_of("/data/shell/secret.json"), Some(0o600));
        assert_eq!(run.disk.mode_of("/data/shell/open.json"), None);
    });
}

/// Such a file was not deleted here, so the one on the host stays.
#[test]
fn a_file_on_a_network_share_that_does_not_answer_is_not_removed_from_the_host() {
    run_in_order(async {
        let folders = Folders {
            project: "/data/shell".to_owned(),
            mirror: "/data/mirror".to_owned(),
        };
        let run = Run::new(folders, Vec::new(), Platform::Linux);
        let on_host = "host-1 /home/dev/app/open.json";
        lock(&run.hosts)
            .held
            .insert(on_host.to_owned(), Some("{}".to_owned()));
        run.pull(Pull {
            name: "a".to_owned(),
            from: None,
            host: None,
            no_files: false,
            declared: Declared {
                home: Vec::new(),
                project: vec!["open.json".to_owned()],
                private: Vec::new(),
            },
        });
        settle_in_order().await;
        run.disk.lose_share("/data/shell");
        assert!(run.sync("a").push(OnConflict::Throw).await.is_err());
        assert_eq!(lock(&run.hosts).held[on_host], Some("{}".to_owned()));
    });
}

#[test]
fn only_an_agent_with_files_on_a_host_is_pulled_for() {
    run_in_order(async {
        let folders = Folders {
            project: "/data/shell".to_owned(),
            mirror: "/data/mirror".to_owned(),
        };
        let run = Run::new(folders, Vec::new(), Platform::Linux);
        let set = |text: &str| {
            let key = "host-1 /home/dev/app/a.json".to_owned();
            lock(&run.hosts).held.insert(key, Some(text.to_owned()));
        };
        let place = |files| {
            CliPlace::Ssh(SshCliPlace {
                host_id: "host-1".to_owned(),
                home: "/home/dev".to_owned(),
                shell_name: "bash".to_owned(),
                local_home: "/data/mirror".to_owned(),
                roots: vec![SshRoot {
                    local: "/data/shell".to_owned(),
                    host: "/home/dev/app".to_owned(),
                }],
                linux_cli_path: None,
                files,
            })
        };
        let ssh = place(Some(FilesOfPlace::of((run.syncs.0.deps.files)("host-1"))));
        let wsl = CliPlace::Wsl(
            kangentic_agent_common::agent::cli::cli_target::WslCliPlace {
                distro: "Ubuntu".to_owned(),
                facts: kangentic_agent_common::agent::wsl_distro::WslDistroFacts {
                    distro: "Ubuntu".to_owned(),
                    home_linux: String::new(),
                    home_unc: String::new(),
                    unc_root: String::new(),
                    interactive_path: String::new(),
                    env: IndexMap::new(),
                    networking_mode:
                        kangentic_agent_common::agent::wsl_distro::NetworkingMode::Unknown,
                },
                linux_cli_path: None,
            },
        );
        let declares = |home, project| RemoteFileDeclaration {
            home,
            project,
            private: &[],
        };
        let (nothing, project) = (declares(&[], &[]), declares(&[], &[".cursor/mcp.json"]));
        let home = declares(&[".gemini/trustedFolders.json"], &[]);
        let pull = async |declaration, place| {
            let pulled = run.syncs.pull_for(declaration, "/data/shell", place).await;
            pulled.unwrap()
        };
        let found = [
            pull(None, Some(&ssh)).await.is_some(),
            pull(Some(&nothing), Some(&ssh)).await.is_some(),
            pull(Some(&project), None).await.is_some(),
            pull(Some(&project), Some(&wsl)).await.is_some(),
            pull(Some(&home), Some(&ssh)).await.is_some(),
        ];
        let one = declares(&[], &["a.json"]);
        let mut seen = Vec::new();
        for (text, fails) in [("1", true), ("2", false), ("3", false)] {
            set(text);
            let pulled = pull(Some(&one), Some(&ssh)).await;
            let started = if fails {
                Err(HostError::new("trust failed"))
            } else {
                Ok("built")
            };
            seen.push(json!(outcome_of(&abandon_on_error(
                pulled.as_ref(),
                started
            ))));
            seen.push(json!(run.disk.left()["/data/shell/a.json"]));
        }
        let read = |call: &Value| call[2].clone();
        let reads: Vec<Value> = lock(&run.hosts).calls.iter().map(read).collect();
        for case in load(env!("CARGO_MANIFEST_DIR"), "host-file-pulls") {
            case.assert_returns(&json!({ "found": found, "seen": seen, "reads": reads }));
        }
    });
}

/// An agent would else start with a file here that its host no longer has.
#[test]
fn a_pull_fails_when_a_file_that_is_gone_on_the_host_cannot_be_removed_here() {
    run_in_order(async {
        let folders = Folders {
            project: "/data/shell".to_owned(),
            mirror: "/data/mirror".to_owned(),
        };
        let run = Run::new(folders, Vec::new(), Platform::Linux);
        let stale = "/data/mirror/.agent.json";
        run.disk.create_directories("/data/mirror").unwrap();
        run.disk.write(stale, b"{}").unwrap();
        run.disk.refuse("unlink", stale);
        run.pull(Pull {
            name: "a".to_owned(),
            from: None,
            host: None,
            no_files: false,
            declared: Declared {
                home: vec![".agent.json".to_owned()],
                project: Vec::new(),
                private: Vec::new(),
            },
        });
        settle_in_order().await;
        let answers = lock(&run.answers).clone();
        assert_eq!(answers.len(), 1);
        assert!(answers[0][1].get("threw").is_some(), "{answers:?}");
        assert!(run.disk.left().contains_key(stale));
    });
}
