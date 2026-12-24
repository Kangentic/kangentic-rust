use std::collections::{HashMap, HashSet, VecDeque};

use base64::Engine;
use kangentic_agent_common::agent::cli_target::SshRoot;
use kangentic_agent_common::files::Files;
use kangentic_analytics_push::analytics::handled_report::RanForBucket;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{
    RemoteTranscriptSearch, RemoteTranscriptSnapshot, StoredCliTarget, StoredSshCliTarget,
    StoredSshCliTargetKind,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::*;
use crate::disk::MemoryDisk;
use crate::testing::{describe_error, outcome_of, run_in_order, settle, settle_in_order, sum};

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

#[derive(Clone, Deserialize)]
struct Answer {
    value: Option<Value>,
    throws: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum RelayStep {
    Here {
        path: String,
        text: Option<String>,
        times: Option<usize>,
    },
    Refuse {
        path: String,
    },
    Allow {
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
    },
    Chunk {
        session: String,
        key: String,
        offset: f64,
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
    for call in [", rename", "permission denied, open"] {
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

#[derive(Default)]
struct Asked {
    calls: Vec<Value>,
    next: HashMap<Method, VecDeque<Answer>>,
    always: HashMap<Method, Answer>,
    holding: HashSet<Method>,
    gates: VecDeque<oneshot::Sender<()>>,
}

/// A host that notes what it is asked, and answers as the steps say.
#[derive(Clone, Default)]
struct FakeFiles(Arc<Mutex<Asked>>);

impl FakeFiles {
    fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        method: Method,
        call: &str,
        host_id: &str,
        detail: &Value,
        usual: Value,
    ) -> Later<Result<T>> {
        let mut asked = lock(&self.0);
        asked.calls.push(json!([call, host_id, detail]));
        let gate = asked.holding.contains(&method).then(|| {
            let (free, freed) = oneshot::channel();
            asked.gates.push_back(free);
            freed
        });
        let state = self.0.clone();
        let pick = move || {
            let mut asked = lock(&state);
            let next = asked.next.get_mut(&method).and_then(VecDeque::pop_front);
            let answer = next.or_else(|| asked.always.get(&method).cloned());
            match answer {
                Some(Answer {
                    throws: Some(message),
                    ..
                }) => Err(HostError::new(message)),
                Some(Answer { value, .. }) => Ok(value.unwrap_or_default()),
                None => Ok(usual),
            }
        };
        drop(asked);
        let read = |answer: Result<Value>| answer.map(|value| serde_json::from_value(value).unwrap());
        match gate {
            None => {
                let answer = pick();
                Box::pin(async move { read(answer) })
            }
            Some(gate) => Box::pin(async move {
                gate.await.unwrap();
                read(pick())
            }),
        }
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

    fn write_file_raw(&self, host_id: &str, path: &str, content: String, mode: u32) -> Later<Result<()>> {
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
        self.told(Method::UnwatchHooks, "unwatchHooks", host_id, &json!(session_id))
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
        self.told(Method::UnwatchFiles, "unwatchFiles", host_id, &json!(session_id))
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

    fn run_command(&self, host_id: &str, request: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        let args: Vec<_> = request.args.iter().map(|arg| shown(arg)).collect();
        let detail = json!({
            "file": request.file, "args": args, "cwd": request.cwd, "timeoutMs": request.timeout_ms,
        });
        let usual = json!({ "code": 0, "stdout": "replaced 10\n", "stderr": "", "timedOut": false });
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
        let parts: Vec<_> = std::iter::once(folder.as_str()).chain(path.split('/')).collect();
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
        let files = registering.files.iter().map(|spec| self.file(spec, "")).collect();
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
            launcher: registering.launcher.map(|launcher| Launcher {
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

fn is_plain_relative_path(path: &str) -> bool {
    !path.starts_with('/') && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// As `isRenameOntoHeldFile` answers on Windows.
fn is_held_on_windows(error: &HostError) -> bool {
    error.syscall.as_deref() == Some("rename") && matches!(error.code(), Some("EPERM" | "EACCES" | "EBUSY"))
}

/// `oversizeAnswer`, as far as the recordings ask it.
fn oversize_answer(answer: &str, size: usize, limit: usize) -> Option<String> {
    let first: Value = serde_json::from_str(answer.lines().next()?).ok()?;
    let id = first.get("id")?;
    let kilobytes = |bytes: usize| (bytes as f64 / 1024.0).round();
    let message = format!(
        "The result is {} KB, more than the {} KB that can reach this host. Ask for less of it, or have the tool save it to a file (the browser tools take saveToFile) and read the file.",
        kilobytes(size),
        kilobytes(limit)
    );
    let error = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": message } });
    Some(format!("{error}\n"))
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
            is_plain_relative_path,
            is_rename_onto_held_file: if platform.is_windows() {
                is_held_on_windows
            } else {
                |_| false
            },
            oversize_answer,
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
            RelayStep::Refuse { path } => self.disk.refuse_to_write(&here(&path)),
            RelayStep::Allow { path } => self.disk.allow_to_write(&here(&path)),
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
            } => {
                let mut event = json!({
                    "type": "hookFile", "sessionId": session, "folder": folder, "name": name, "content": content,
                });
                if let Some(claim) = claim {
                    event["claim"] = claim.into();
                }
                let event = serde_json::from_value(event).unwrap();
                self.relay.deliver(HookFileEvent::read(&event).unwrap());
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
                    "type": "fileChunk", "sessionId": session, "key": key, "offset": offset, "reset": reset,
                    "data": base64::engine::general_purpose::STANDARD.encode(text),
                });
                if let Some(size) = size {
                    event["size"] = size.into();
                }
                let event = serde_json::from_value(event).unwrap();
                self.relay.deliver_chunk(&FileChunkEvent::read(&event).unwrap());
            }
            RelayStep::Dispose => self.relay.dispose(),
            RelayStep::Answer {
                method,
                always: true,
                answer,
            } => {
                lock(&self.files.0).always.insert(method, answer);
            }
            RelayStep::Answer { method, answer, .. } => {
                lock(&self.files.0)
                    .next
                    .entry(method)
                    .or_default()
                    .push_back(answer);
            }
            RelayStep::Hold { method } => {
                lock(&self.files.0).holding.insert(method);
            }
            RelayStep::Unhold { method } => {
                lock(&self.files.0).holding.remove(&method);
            }
            RelayStep::Free => lock(&self.files.0).gates.pop_front().unwrap().send(()).unwrap(),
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
            "answers": *lock(&self.answers), "readers": *lock(&self.readers), "calls": lock(&self.files.0).calls, "told": *lock(&self.told),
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
