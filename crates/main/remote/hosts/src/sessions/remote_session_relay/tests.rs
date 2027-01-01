use base64::Engine;
use kangentic_agent_common::agent::cli::cli_target::SshRoot;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{
    Number, RemoteTranscriptSearch, RemoteTranscriptSnapshot, StoredCliTarget, StoredSshCliTarget,
    StoredSshCliTargetKind,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;
use crate::disk::MemoryDisk;
use crate::testing::{
    Answer, Answers, describe_error, outcome_of, run_in_order, settle, settle_in_order, sum,
};

const START_MS: u64 = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Method {
    WriteFiles,
    WriteFileRaw,
    WatchHooks,
    UnwatchHooks,
    WatchFiles,
    UnwatchFiles,
    RemoveFiles,
    RemoveEmptyDirectories,
    RunCommand,
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum FileSpec {
    Plain(String),
    #[serde(rename_all = "camelCase")]
    Search {
        directory: String,
        depth: Number,
        file_name: String,
        local_path: String,
    },
}

#[derive(Clone, Deserialize)]
struct Index {
    path: String,
    folder: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Exports {
    local_path: String,
    asks: Option<Vec<String>>,
    #[serde(default)]
    none: bool,
}

#[derive(Clone, Default, Deserialize)]
struct Transcripts {
    #[serde(default)]
    files: Vec<FileSpec>,
    index: Option<Index>,
    exports: Option<Exports>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StagedLauncher {
    file_path: String,
    contents: Option<String>,
}

#[derive(Deserialize)]
struct Registering {
    #[serde(rename = "as")]
    name: String,
    session: String,
    host: Option<String>,
    #[serde(default)]
    extra: Vec<String>,
    launcher: Option<StagedLauncher>,
    #[serde(default)]
    files: Vec<FileSpec>,
    id: Option<String>,
    transcripts: Option<Transcripts>,
    seed: Option<RemoteResumeSeed>,
    #[serde(default)]
    reattach: bool,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum RelayStep {
    Here {
        path: String,
        text: Option<String>,
        times: Option<usize>,
    },
    Empty {
        path: String,
    },
    Refuse {
        path: String,
    },
    Allow {
        path: String,
    },
    Keep {
        path: String,
    },
    Register(Box<Registering>),
    Release {
        #[serde(rename = "as")]
        name: String,
        session: String,
    },
    Settled {
        #[serde(rename = "as")]
        name: String,
        session: String,
    },
    Id {
        session: String,
        id: String,
    },
    Hook {
        session: String,
        folder: String,
        name: String,
        content: String,
        claim: Option<bool>,
        times: Option<usize>,
    },
    Chunk {
        session: String,
        key: String,
        offset: Option<f64>,
        text: String,
        size: Option<u64>,
        #[serde(default)]
        reset: bool,
    },
    Dispose,
    Answer {
        method: Method,
        #[serde(default)]
        always: bool,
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
    Advance {
        ms: u64,
    },
}

#[derive(Deserialize)]
struct Step {
    #[serde(flatten)]
    step: RelayStep,
    #[serde(default)]
    together: bool,
}

#[derive(Clone, Deserialize)]
struct Folders {
    project: String,
    mirror: String,
}

type Told = Arc<Mutex<Vec<Value>>>;

/// The words of a failed swap hold the process id, and the recording does not name a refused file.
fn reason(text: &str) -> String {
    for call in [
        ", rename",
        "permission denied, open",
        "permission denied, unlink",
    ] {
        if let Some((before, _)) = text.split_once(&format!("{call} ")) {
            return format!("{before}{call}");
        }
    }
    text.to_owned()
}

struct TellReports(Told);

impl Reporter for TellReports {
    fn report(
        &self,
        source: ReportSource,
        error: &HostError,
        stage: &str,
        ran_for: Option<RanForBucket>,
    ) -> bool {
        assert_eq!((source, ran_for), (ReportSource::SessionRelay, None));
        let mut described = describe_error(error);
        described["message"] = reason(error.message()).into();
        lock(&self.0).push(json!({ "report": [described, { "tags": { "stage": stage } }] }));
        false
    }
}

fn shown(text: &str) -> Value {
    let units = text.encode_utf16().count();
    if units > 300 {
        json!([units, sum(text.as_bytes())])
    } else {
        json!(text)
    }
}

/// A host that notes what it is asked, and answers as the steps say.
#[derive(Clone, Default)]
struct FakeFiles {
    calls: Arc<Mutex<Vec<Value>>>,
    answers: Answers<Method>,
}

impl FakeFiles {
    fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        method: Method,
        call: &str,
        host_id: &str,
        detail: &Value,
        usual: Value,
    ) -> Later<Result<T>> {
        lock(&self.calls).push(json!([call, host_id, detail]));
        self.answers.ask(method, move || Ok(usual))
    }
    fn told(&self, method: Method, call: &str, host_id: &str, detail: &Value) -> Later<Result<()>> {
        done(self.ask::<Value>(method, call, host_id, detail, json!({})))
    }
}

impl RemoteSessionFiles for FakeFiles {
    fn write_files(
        &self,
        host_id: &str,
        files: Vec<HostFileWrite>,
        directories: Option<Vec<String>>,
    ) -> Later<Result<HostWriteResult>> {
        let mut writes = json!(files);
        for (write, file) in writes.as_array_mut().unwrap().iter_mut().zip(&files) {
            write["content"] = shown(&file.content);
        }
        let detail = json!([writes, directories]);
        let usual = json!({ "written": files.len() });
        self.ask(Method::WriteFiles, "writeFiles", host_id, &detail, usual)
    }

    fn write_file_raw(
        &self,
        host_id: &str,
        path: &str,
        content: String,
        mode: u32,
    ) -> Later<Result<()>> {
        let detail = json!([path, shown(&content), mode]);
        self.told(Method::WriteFileRaw, "writeFileRaw", host_id, &detail)
    }

    fn watch_hooks(
        &self,
        host_id: &str,
        session_id: &str,
        directory: &str,
        status_file: &str,
    ) -> Later<Result<()>> {
        let detail = json!([session_id, directory, status_file]);
        self.told(Method::WatchHooks, "watchHooks", host_id, &detail)
    }

    fn unwatch_hooks(&self, host_id: &str, session_id: &str) -> Later<Result<()>> {
        self.told(
            Method::UnwatchHooks,
            "unwatchHooks",
            host_id,
            &json!(session_id),
        )
    }

    fn watch_files(
        &self,
        host_id: &str,
        session_id: &str,
        files: Vec<WatchedFile>,
        searches: Vec<HostFileSearch>,
    ) -> Later<Result<WatchFilesAnswer>> {
        let usual = json!({ "watching": true, "sizes": {}, "searching": true, "restarts": true });
        let detail = json!([session_id, files, searches]);
        self.ask(Method::WatchFiles, "watchFiles", host_id, &detail, usual)
    }

    fn unwatch_files(&self, host_id: &str, session_id: &str) -> Later<Result<()>> {
        self.told(
            Method::UnwatchFiles,
            "unwatchFiles",
            host_id,
            &json!(session_id),
        )
    }

    fn remove_files(
        &self,
        host_id: &str,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        let usual = json!({ "removed": paths.len() });
        self.ask(
            Method::RemoveFiles,
            "removeFiles",
            host_id,
            &json!([paths, expect]),
            usual,
        )
    }

    fn remove_empty_directories(&self, host_id: &str, paths: Vec<String>) -> Later<Result<()>> {
        let (method, call) = (Method::RemoveEmptyDirectories, "removeEmptyDirectories");
        self.told(method, call, host_id, &json!(paths))
    }

    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>> {
        let args: Vec<_> = request.args.iter().map(|arg| shown(arg)).collect();
        let detail = json!({
            "file": request.file, "args": args, "cwd": request.cwd, "timeoutMs": request.timeout_ms,
        });
        let usual =
            json!({ "code": 0, "stdout": "replaced 10\n", "stderr": "", "timedOut": false });
        self.ask(Method::RunCommand, "runCommand", host_id, &detail, usual)
    }
}

/// Where the steps' paths are on this computer.
#[derive(Clone)]
struct Places {
    folders: Folders,
    platform: Platform,
}

impl Places {
    fn here(&self, path: &str) -> String {
        let (folder, path) = if let Some(path) = path.strip_prefix('/') {
            (self.platform.dirname(&self.folders.project), path)
        } else if let Some(path) = path.strip_prefix("~/") {
            (self.folders.mirror.clone(), path)
        } else {
            (self.folders.project.clone(), path)
        };
        let parts: Vec<_> = std::iter::once(folder.as_str())
            .chain(path.split('/'))
            .collect();
        self.platform.join(&parts)
    }

    fn file(&self, spec: &FileSpec, id: &str) -> RemoteTranscriptFile {
        let at = |path: &str| self.here(&path.replace("{id}", id));
        match spec {
            FileSpec::Plain(path) => RemoteTranscriptFile::Path(at(path)),
            FileSpec::Search {
                directory,
                depth,
                file_name,
                local_path,
            } => RemoteTranscriptFile::RemoteTranscriptSearch(RemoteTranscriptSearch {
                directory: at(directory),
                depth: *depth,
                file_name: file_name.clone(),
                local_path: at(local_path),
            }),
        }
    }

    fn source(&self, transcripts: Transcripts, told: &Told) -> RemoteTranscriptSource {
        let Transcripts {
            files,
            index,
            exports,
        } = transcripts;
        let index = index.map(|index| {
            let told = told.clone();
            RemoteTranscriptIndex {
                path: self.here(&index.path),
                folder: index.folder,
                session_ids_in: Arc::new(move |text| {
                    lock(&told).push(json!({ "asked": text }));
                    let lines = text.split('\n').filter(|line| !line.is_empty());
                    lines.map(str::to_owned).collect()
                }),
            }
        });
        let places = self.clone();
        let files: exports::FilesOfSession =
            Arc::new(move |id| files.iter().map(|spec| places.file(spec, id)).collect());
        let (places, told) = (self.clone(), told.clone());
        RemoteTranscriptSource {
            files,
            index,
            snapshot: exports.map(|exports| -> exports::SnapshotOf {
                Arc::new(move |id, run_program| {
                    let (places, told, exports) = (places.clone(), told.clone(), exports.clone());
                    Box::pin(async move {
                        if exports.none {
                            return Ok(None);
                        }
                        if let Some(asks) = exports.asks {
                            let answer = run_program(asks[0].clone(), asks[1..].to_vec()).await?;
                            let answered = json!({ "code": answer.code, "stdout": answer.stdout });
                            lock(&told).push(json!({ "answered": answered }));
                            if answer.code != Some(0) {
                                return Ok(None);
                            }
                        }
                        Ok(Some(RemoteTranscriptSnapshot {
                            file: "agent".to_owned(),
                            local_path: places.here(&exports.local_path.replace("{id}", &id)),
                            args: vec!["export".to_owned(), id],
                            cwd: "/home/dev/app".to_owned(),
                        }))
                    })
                })
            }),
        }
    }

    fn registration(&self, registering: Registering, told: &Told) -> RemoteSessionRegistration {
        let host_id = registering.host.unwrap_or_else(|| "host-1".to_owned());
        let session_directory = self.here(&format!(".kangentic/sessions/{}", registering.session));
        let files = registering
            .files
            .iter()
            .map(|spec| self.file(spec, ""))
            .collect();
        RemoteSessionRegistration {
            host_id: host_id.clone(),
            session_id: registering.session,
            place: SshCliPlace {
                host_id,
                home: "/home/dev".to_owned(),
                shell_name: "sh".to_owned(),
                local_home: self.folders.mirror.clone(),
                roots: vec![SshRoot {
                    local: self.folders.project.clone(),
                    host: "/home/dev/app".to_owned(),
                }],
                linux_cli_path: None,
                files: None,
            },
            status_output_path: self.platform.join(&[&session_directory, "status.json"]),
            local_session_directory: session_directory,
            extra_files: registering.extra,
            launcher: registering.launcher.map(|launcher| RemoteLauncher {
                file_path: launcher.file_path,
                contents: launcher.contents,
            }),
            transcript_files: files,
            agent_session_id: registering.id,
            transcripts: registering
                .transcripts
                .map(|transcripts| self.source(transcripts, told)),
            resume_seed: registering.seed.map(|seed| RemoteResumeSeed {
                source: self.here(&seed.source),
                target: self.here(&seed.target),
            }),
            reattach: registering.reattach,
        }
    }
}

/// As `isRenameOntoHeldFile` answers on Windows.
fn is_held_on_windows(error: &HostError) -> bool {
    error.syscall.as_deref() == Some("rename")
        && matches!(error.code(), Some("EPERM" | "EACCES" | "EBUSY"))
}

struct Run {
    places: Places,
    disk: Arc<MemoryDisk>,
    files: FakeFiles,
    told: Told,
    answers: Told,
    readers: Told,
    relay: RemoteSessionRelay,
}

impl Run {
    fn new(folders: Folders, platform: Platform) -> Self {
        let disk = Arc::new(MemoryDisk::default());
        let (files, told) = (FakeFiles::default(), Told::default());
        let logged = told.clone();
        let relay = RemoteSessionRelay::new(RemoteSessionRelayDeps {
            files: Arc::new(files.clone()),
            disk: disk.clone(),
            platform,
            clock: Arc::new(|| START_MS),
            reporter: Arc::new(TellReports(told.clone())),
            log: Arc::new(move |line| lock(&logged).push(json!({ "log": reason(line) }))),
            is_rename_onto_held_file: if platform.is_windows() {
                is_held_on_windows
            } else {
                |_| false
            },
        });
        let found = told.clone();
        relay.on_session_id_found(Arc::new(move |session, id| {
            lock(&found).push(json!({ "found": [session, id] }));
        }));
        Self {
            places: Places { folders, platform },
            disk,
            files,
            told,
            answers: Told::default(),
            readers: Told::default(),
            relay,
        }
    }

    fn answer(&self, name: String, work: impl Future<Output = Result<()>> + Send + 'static) {
        let answers = self.answers.clone();
        tokio::spawn(async move {
            let outcome = outcome_of(&work.await.map(|()| "done"));
            lock(&answers).push(json!([name, outcome]));
        });
    }

    async fn step(&self, step: RelayStep) {
        let here = |path: &str| self.places.here(path);
        match step {
            RelayStep::Here {
                path,
                text: Some(text),
                times,
            } => {
                let path = here(&path);
                self.disk
                    .create_directories(&self.places.platform.dirname(&path))
                    .unwrap();
                self.disk
                    .write(&path, text.repeat(times.unwrap_or(1)).as_bytes())
                    .unwrap();
            }
            RelayStep::Here { path, .. } => drop(self.disk.remove_file(&here(&path))),
            RelayStep::Empty { path } => self.disk.remove_tree(&here(&path)).unwrap(),
            RelayStep::Refuse { path } => self.disk.refuse_to_write(&here(&path)),
            RelayStep::Allow { path } => self.disk.allow_to_write(&here(&path)),
            RelayStep::Keep { path } => self.disk.refuse("unlink", &here(&path)),
            RelayStep::Register(registering) => {
                let name = registering.name.clone();
                let registration = self.places.registration(*registering, &self.told);
                self.answer(name, self.relay.register(registration));
            }
            RelayStep::Release { name, session } => {
                self.answer(name, self.relay.release(&session).map(Ok));
            }
            RelayStep::Settled { name, session } => {
                let readers = self.readers.clone();
                match self.relay.transcript_settled(&session) {
                    Some(settled) => drop(tokio::spawn(async move {
                        settled.await;
                        lock(&readers).push(json!(name));
                    })),
                    None => lock(&readers).push(json!([name, null])),
                }
            }
            RelayStep::Id { session, id } => self.relay.set_agent_session_id(&session, &id),
            RelayStep::Hook {
                session,
                folder,
                name,
                content,
                claim,
                times,
            } => {
                for index in 0..times.unwrap_or(1) {
                    let name = name.replace('#', &index.to_string());
                    let mut event = json!({
                        "type": "hookFile", "sessionId": session, "folder": folder, "name": name, "content": content,
                    });
                    if let Some(claim) = claim {
                        event["claim"] = claim.into();
                    }
                    let event = serde_json::from_value(event).unwrap();
                    self.relay.deliver(HookFileEvent::read(&event).unwrap());
                }
            }
            RelayStep::Chunk {
                session,
                key,
                offset,
                text,
                size,
                reset,
            } => {
                let mut event = json!({
                    "type": "fileChunk", "sessionId": session, "key": key, "reset": reset,
                    "data": base64::engine::general_purpose::STANDARD.encode(text),
                });
                if let Some(offset) = offset {
                    event["offset"] = offset.into();
                }
                if let Some(size) = size {
                    event["size"] = size.into();
                }
                let event = serde_json::from_value(event).unwrap();
                self.relay
                    .deliver_chunk(&FileChunkEvent::read(&event).unwrap());
            }
            RelayStep::Dispose => self.relay.dispose(),
            RelayStep::Answer {
                method,
                always,
                answer,
            } => self.files.answers.queue(method, answer, always),
            RelayStep::Hold { method } => self.files.answers.hold(method),
            RelayStep::Unhold { method } => self.files.answers.unhold(method),
            RelayStep::Free => self.files.answers.free(),
            RelayStep::Advance { ms } => {
                for _ in 0..ms.div_ceil(50) {
                    tokio::time::advance(Duration::from_millis(50)).await;
                    settle().await;
                }
            }
        }
    }

    fn result(&self) -> Value {
        let has = ["s1", "s2"].map(|session| self.relay.has(session));
        json!({
            "answers": *lock(&self.answers), "readers": *lock(&self.readers), "calls": *lock(&self.files.calls), "told": *lock(&self.told),
            "has": has,
        })
    }
}

fn runs_as_the_original_does(fixture: &str, platform: Platform) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        run_in_order(async {
            let run = Run::new(case.argument(0), platform);
            for Step { step, together } in case.argument::<Vec<Step>>(1) {
                run.step(step).await;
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
fn keeps_a_session_in_step_from_linux() {
    runs_as_the_original_does("session-relay-linux", Platform::Linux);
}

#[test]
fn keeps_a_session_in_step_from_windows() {
    runs_as_the_original_does("session-relay-win32", Platform::Windows);
}

#[test]
fn reads_what_an_export_said() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "snapshot-answer") {
        case.assert_returns(&read_snapshot_answer(&case.argument::<String>(0)));
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "snapshot-delay") {
        case.assert_returns(&Number::new(next_snapshot_delay_ms(case.argument(0))));
    }
}

/// What a host's shell does with the export of a conversation: the file is swapped only for a whole new text.
#[cfg(unix)]
#[test]
#[ignore = "needs the VM"]
fn a_hosts_shell_swaps_an_export_in_only_when_it_is_whole_and_new() {
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("a chat").join("export.json");
    let export = |program: &str| {
        let ran = std::process::Command::new("sh")
            .args(["-c", super::exports::SNAPSHOT_SCRIPT, "sh"])
            .arg(&target)
            .args(["sh", "-c", program])
            .output()
            .unwrap();
        let said = String::from_utf8(ran.stdout).unwrap();
        let failed = String::from_utf8(ran.stderr).unwrap();
        (ran.status.code().unwrap(), said, failed)
    };
    let kept = || std::fs::read_to_string(&target).unwrap();
    let is = |code: i32, said: &str, failed: &str| (code, said.to_owned(), failed.to_owned());

    assert_eq!(export("printf one"), is(0, "replaced 3\n", ""));
    assert_eq!(kept(), "one");
    assert_eq!(export("printf one"), is(0, "unchanged 3\n", ""));
    assert_eq!(export("printf longer"), is(0, "replaced 6\n", ""));
    // A program that fails half way, and one that prints nothing.
    let half = "printf half; printf 'no such session' >&2; exit 3";
    assert_eq!(export(half), is(3, "", "no such session"));
    assert_eq!(export("true"), is(71, "", ""));
    assert_eq!(kept(), "longer");
    let left = std::fs::read_dir(target.parent().unwrap()).unwrap().count();
    assert_eq!(left, 1, "no half file is left");
}

/// `remoteTranscriptSource` with a parser that knows nothing, and with none.
#[test]
fn a_parser_that_names_nothing_gives_an_empty_source() {
    struct Silent;
    impl TranscriptParser for Silent {}
    let request = TranscriptRequest {
        cwd: "/home/dev/app".to_owned(),
        cli_target: StoredCliTarget::StoredSshCliTarget(StoredSshCliTarget {
            kind: StoredSshCliTargetKind::Ssh,
            host_id: "host-1".to_owned(),
            home: "/home/dev".to_owned(),
            shell_name: "sh".to_owned(),
            local_home: String::new(),
            roots: Vec::new(),
            linux_cli_path: None,
        }),
        session_directory: "/data/session".to_owned(),
    };
    for parser in [None, Some(Arc::new(Silent) as Arc<dyn TranscriptParser>)] {
        let source = remote_transcript_source(parser, request.clone());
        assert!((source.files)("abc").is_empty());
        assert!(source.index.is_none() && source.snapshot.is_none());
    }
}

#[test]
fn an_agent_that_exports_without_saying_how_has_nothing_to_export() {
    struct Exporting;
    impl TranscriptParser for Exporting {
        fn exports_transcripts(&self) -> bool {
            true
        }
    }
    let request = TranscriptRequest {
        cwd: "/home/dev/app".to_owned(),
        cli_target: StoredCliTarget::StoredSshCliTarget(StoredSshCliTarget {
            kind: StoredSshCliTargetKind::Ssh,
            host_id: "host-1".to_owned(),
            home: "/home/dev".to_owned(),
            shell_name: "sh".to_owned(),
            local_home: String::new(),
            roots: Vec::new(),
            linux_cli_path: None,
        }),
        session_directory: "/data/session".to_owned(),
    };
    let source = remote_transcript_source(Some(Arc::new(Exporting)), request);
    let export = source.snapshot.expect("the agent exports");
    run_in_order(async move {
        let runs_nothing: RemoteProgramRunner = Arc::new(|file, _| panic!("{file} is not to run"));
        let exported = export("abc".to_owned(), runs_nothing).await;
        assert!(exported.unwrap().is_none());
    });
}

/// A session would else start on its host without its settings, and nobody would know.
#[test]
fn a_session_file_that_cannot_be_read_is_not_taken_for_one_that_is_not_there() {
    run_in_order(async {
        let folders = Folders {
            project: "/data/app".to_owned(),
            mirror: "/data/mirror".to_owned(),
        };
        let run = Run::new(folders, Platform::Linux);
        let file = "/data/app/settings.json";
        let send = || {
            run.relay
                .0
                .file_to_send(file, "/home/dev/settings.json".to_owned(), 0o600)
        };
        assert!(send().await.unwrap().is_none());
        run.disk.create_directories("/data/app").unwrap();
        run.disk.write(file, b"{}").unwrap();
        run.disk.refuse("read", file);
        assert!(send().await.is_err());
    });
}

fn linux_run() -> Run {
    let folders = Folders {
        project: "/data/app".to_owned(),
        mirror: "/data/mirror".to_owned(),
    };
    Run::new(folders, Platform::Linux)
}

async fn play(run: &Run, steps: Value) {
    for step in serde_json::from_value::<Vec<Step>>(steps).unwrap() {
        run.step(step.step).await;
        settle_in_order().await;
    }
}

/// How many times the host was asked for something with these words in it.
fn asked_for(run: &Run, words: &str) -> usize {
    let calls = lock(&run.files.calls);
    let has = |call: &&Value| call.to_string().contains(words);
    calls.iter().filter(has).count()
}

fn told(run: &Run, words: &str) -> bool {
    run.result()["told"].to_string().contains(words)
}

fn exporting(name: &str, session: &str, id: &str) -> Value {
    json!({
        "do": "register", "as": name, "session": session, "id": id,
        "transcripts": { "exports": { "localPath": ".kangentic/export.json" } },
    })
}

/// The release of the session before removes the file that the next one of the conversation follows.
#[test]
fn an_export_waits_for_the_release_of_the_session_before_it_of_the_same_conversation() {
    run_in_order(async {
        let run = linux_run();
        play(
            &run,
            json!([
                exporting("r1", "s1", "chat"),
                exporting("r2", "s2", "chat"),
                { "do": "hold", "method": "runCommand" },
                { "do": "release", "as": "x1", "session": "s1" },
                { "do": "release", "as": "x2", "session": "s2" },
            ]),
        )
        .await;
        assert_eq!(asked_for(&run, "\"export\""), 1);
        play(
            &run,
            json!([{ "do": "unhold", "method": "runCommand" }, { "do": "free" }]),
        )
        .await;
        assert_eq!(asked_for(&run, "\"export\""), 2);
    });
}

#[test]
fn a_conversation_with_an_empty_name_is_not_exported() {
    run_in_order(async {
        let run = linux_run();
        play(
            &run,
            json!([
                exporting("r1", "s1", ""),
                { "do": "release", "as": "x1", "session": "s1" },
            ]),
        )
        .await;
        assert_eq!(asked_for(&run, "\"export\""), 0);
    });
}

fn indexed(session: &str) -> Value {
    json!({
        "do": "register", "as": session, "session": session,
        "transcripts": {
            "files": ["~/.agent/{id}.jsonl"],
            "index": { "path": "~/.agent/index.jsonl", "folder": "/home/dev/app" },
        },
    })
}

fn line_of_the_index() -> Value {
    json!({ "do": "chunk", "session": "s1", "key": "0", "offset": 0, "text": "mine\n", "size": 5 })
}

#[test]
fn a_session_without_an_index_is_no_rival_for_the_name_of_a_conversation() {
    run_in_order(async {
        let run = linux_run();
        let other = json!({ "do": "register", "as": "s2", "session": "s2" });
        play(&run, json!([indexed("s1"), other, line_of_the_index()])).await;
        assert!(told(&run, r#"{"found":["s1","mine"]}"#), "{}", run.result());
    });
}

#[test]
fn an_index_that_cannot_be_read_names_no_conversation() {
    run_in_order(async {
        let run = linux_run();
        play(&run, json!([indexed("s1")])).await;
        let index = run.places.here("~/.agent/index.jsonl");
        run.disk.refuse("read", &index);
        play(&run, json!([line_of_the_index()])).await;
        assert!(!told(&run, "found"), "{}", run.result());
    });
}

/// A host asked to tail for a session that was released goes on tailing for ever.
#[test]
fn a_line_that_comes_during_a_release_does_not_ask_the_host_to_tail_again() {
    run_in_order(async {
        let run = linux_run();
        play(
            &run,
            json!([
                indexed("s1"),
                { "do": "answer", "method": "watchFiles", "throws": "no answer" },
                { "do": "id", "session": "s1", "id": "abc" },
                { "do": "hold", "method": "unwatchFiles" },
                { "do": "release", "as": "x1", "session": "s1" },
            ]),
        )
        .await;
        assert_eq!(asked_for(&run, "unwatchFiles"), 1);
        let watched = asked_for(&run, "\"watchFiles\"");
        play(&run, json!([line_of_the_index()])).await;
        assert_eq!(asked_for(&run, "\"watchFiles\""), watched);
    });
}

/// A copy that silently stops growing looks like an agent that stopped talking.
#[test]
fn a_copy_that_cannot_be_looked_at_or_written_is_told_of() {
    for call in ["access", "write"] {
        run_in_order(async {
            let run = linux_run();
            let chunk = |offset: u64| json!({ "do": "chunk", "session": "s1", "key": "0", "offset": offset, "text": "ab" });
            let register = json!({
                "do": "register", "as": "r1", "session": "s1", "files": ["~/.agent/t.jsonl"],
            });
            play(&run, json!([register, chunk(0)])).await;
            assert!(!told(&run, "could not write the transcript"));
            run.disk.refuse(call, &run.places.here("~/.agent/t.jsonl"));
            play(&run, json!([chunk(2)])).await;
            assert!(
                told(&run, "could not write the transcript for s1: "),
                "{call}: {}",
                run.result()
            );
        });
    }
}
