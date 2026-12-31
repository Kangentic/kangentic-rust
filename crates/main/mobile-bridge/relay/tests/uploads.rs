//! The files a phone sends, against recordings of the original. What the recorder cannot reach, the copy to an
//! SSH host and the sweep, runs the cases of the original's own tests.

use crate::common;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{PausedClock, START, Step, cases, settle, steps, wait};
use futures_util::future::join_all;
use kangentic_analytics::outside::{BoxError, Files, Platform, SystemFiles};
use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports, system_code};
use kangentic_mobile_bridge_relay::uploads::files::UploadFiles;
use kangentic_mobile_bridge_relay::uploads::names::{
    parse_upload_folder_name, stored_upload_name, upload_folder_name,
};
use kangentic_mobile_bridge_relay::uploads::paste::{
    PasteError, PastePlace, PasteRefusal, PasteSessions, PastedUploads, Pasting,
    SessionPathContext, paste_uploads_into_session, upload_packets_for_session,
};
use kangentic_mobile_bridge_relay::uploads::resolve::resolve_finished_uploads;
use kangentic_mobile_bridge_relay::uploads::store::{
    AgentPathOutcome, BeginOutcome, HOST_COPY_WAIT, HostCopying, NewUpload, PASTED_MARKER,
    PASTED_UPLOAD_RETENTION_MS, PieceOutcome, ProjectHosts, StagedUpload,
    UNUSED_UPLOAD_RETENTION_MS, UploadError, UploadFacts, UploadStore, UploadStoreParts,
};
use kangentic_mobile_bridge_relay::uploads::sweep::{
    DeletingTree, SweepOutside, TreeDeletion, VerifiedOwnership, sweep_expired_uploads,
};
use kangentic_protocol::crypto::random::{RandomError, RandomSource};
use kangentic_shared_domain::terminal::convert_path_for_shell;
use kangentic_shared_types::{PastedImageCapability, StoredCliTarget};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

const HOUR: i64 = 60 * 60_000;
const PROJECT: &str = "/projects/app";

// ---------------------------------------------------------------- the world

type FilesAndFolders = (BTreeMap<String, Vec<u8>>, HashSet<String>);

/// Files and folders in memory, as the recorder keeps them.
#[derive(Default)]
struct Disk {
    held: Mutex<FilesAndFolders>,
    /// How many of the next deletions fail, as Windows does for a file that is open.
    busy: AtomicUsize,
}

fn key(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

fn missing() -> io::Error {
    io::ErrorKind::NotFound.into()
}

fn is_in(entry: &str, folder: &str) -> bool {
    entry
        .strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Disk {
    fn with(files: &BTreeMap<String, String>) -> Arc<Self> {
        let files = files.iter();
        let files = files.map(|(path, text)| (path.clone(), text.clone().into_bytes()));
        let disk = Self::default();
        disk.held.lock().unwrap().0 = files.collect();
        Arc::new(disk)
    }

    fn all(&self) -> BTreeMap<String, String> {
        let held = self.held.lock().unwrap();
        let files = held.0.iter();
        files
            .map(|(path, bytes)| (path.clone(), String::from_utf8(bytes.clone()).unwrap()))
            .collect()
    }

    fn has(&self, folder: &Path) -> bool {
        let (held, folder) = (self.held.lock().unwrap(), key(folder));
        held.0
            .keys()
            .chain(&held.1)
            .any(|entry| is_in(entry, &folder))
    }

    fn put(&self, path: &Path, text: &str) {
        let mut held = self.held.lock().unwrap();
        held.0.insert(key(path), text.as_bytes().to_vec());
    }
}

impl Files for Disk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let held = self.held.lock().unwrap();
        held.0.get(&key(path)).cloned().ok_or_else(missing)
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        if !self.has(path.parent().unwrap()) {
            return Err(missing());
        }
        self.put(path, text);
        Ok(())
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        let mut held = self.held.lock().unwrap();
        let path = key(path);
        // A file where one of the folders goes.
        if held.0.keys().any(|file| is_in(&path, file)) {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        held.1.insert(path);
        Ok(())
    }

    fn rename(&self, _from: &Path, _to: &Path) -> io::Result<()> {
        panic!("an upload is never renamed")
    }
}

impl UploadFiles for Disk {
    fn names_in(&self, folder: &Path) -> io::Result<Vec<String>> {
        if !self.has(folder) {
            return Err(missing());
        }
        let (held, folder) = (self.held.lock().unwrap(), format!("{}/", key(folder)));
        let entries = held.0.keys().chain(&held.1);
        let names = entries.filter_map(|entry| entry.strip_prefix(&folder)?.split('/').next());
        let names: std::collections::BTreeSet<String> = names.map(str::to_owned).collect();
        Ok(names.into_iter().collect())
    }

    fn write_at(&self, path: &Path, offset: u64, bytes: &[u8]) -> io::Result<()> {
        let mut held = self.held.lock().unwrap();
        let file = held.0.get_mut(&key(path)).ok_or_else(missing)?;
        let start = usize::try_from(offset).unwrap();
        file.resize(file.len().max(start + bytes.len()), 0);
        file[start..start + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        let fails = |left: usize| left.checked_sub(1);
        if self
            .busy
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, fails)
            .is_ok()
        {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        let (mut held, folder) = (self.held.lock().unwrap(), key(folder));
        held.0.retain(|file, _| !is_in(file, &folder));
        held.1.retain(|entry| !is_in(entry, &folder));
        Ok(())
    }
}

/// Ids that count up, as the recording's do.
#[derive(Default)]
struct CountedIds(AtomicU8);

impl RandomSource for CountedIds {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        bytes.fill(0);
        *bytes.last_mut().unwrap() = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(())
    }
}

#[derive(Default)]
struct Reports(Mutex<Vec<Value>>);

impl BridgeReports for Reports {
    fn report(&self, report: BridgeReport) {
        let tags = report.tags.iter();
        let tags: Value = tags.map(|(name, tag)| (*name, tag.as_str())).collect();
        let shown = json!({ "code": report.failure.code, "tags": tags });
        self.0.lock().unwrap().push(shown);
    }
}

/// How a copy to the host ends.
enum Copy {
    Done,
    Fails(&'static str),
    Breaks(&'static str),
    Later(oneshot::Receiver<()>),
}

/// The SSH host of every project, when it has one.
#[derive(Default)]
struct Hosts {
    is_remote: AtomicBool,
    /// The next copies. One that is not named is done at once.
    copies: Mutex<VecDeque<Copy>>,
    asked: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl Hosts {
    fn copies_started(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

impl ProjectHosts for Hosts {
    fn path_on_host(&self, _project_path: &Path, local_path: &Path) -> Option<String> {
        let name = local_path.file_name().unwrap().to_str().unwrap();
        self.is_remote
            .load(Ordering::SeqCst)
            .then(|| format!("/host/{name}"))
    }

    fn copy_to_host(&self, project_path: &Path, local_path: &Path) -> HostCopying {
        let mut asked = self.asked.lock().unwrap();
        asked.push((project_path.to_owned(), local_path.to_owned()));
        let copy = self
            .copies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Copy::Done);
        Box::pin(async {
            match copy {
                Copy::Done => Ok(None),
                Copy::Fails(reason) => Ok(Some(reason.to_owned())),
                Copy::Breaks(message) => Err(message.into()),
                Copy::Later(done) => {
                    done.await?;
                    Ok(None)
                }
            }
        })
    }
}

struct World {
    disk: Arc<Disk>,
    hosts: Arc<Hosts>,
    reports: Arc<Reports>,
    store: UploadStore,
}

impl World {
    fn new(files: &BTreeMap<String, String>) -> Self {
        let disk = Disk::with(files);
        let (hosts, reports) = (Arc::new(Hosts::default()), Arc::new(Reports::default()));
        let store = UploadStore::new(UploadStoreParts {
            files: Arc::clone(&disk) as Arc<dyn UploadFiles>,
            hosts: Arc::clone(&hosts) as Arc<dyn ProjectHosts>,
            reports: Arc::clone(&reports) as Arc<dyn BridgeReports>,
            random: Arc::new(CountedIds::default()),
            clock: PausedClock::start(),
            runtime: Handle::current(),
        });
        Self {
            disk,
            hosts,
            reports,
            store,
        }
    }

    fn on_host() -> Self {
        let world = Self::new(&BTreeMap::new());
        world.hosts.is_remote.store(true, Ordering::SeqCst);
        world
    }

    async fn begin(&self, size_bytes: u64) -> Arc<StagedUpload> {
        match self
            .store
            .begin(new_upload("phone-1", "a.bin", size_bytes))
            .await
        {
            Ok(BeginOutcome::Begun(upload)) => upload,
            other => panic!("{other:?}"),
        }
    }

    async fn finished(&self) -> Arc<StagedUpload> {
        let upload = self.begin(1).await;
        let written = self.store.append_piece(&upload, 0, vec![1]).await;
        assert_eq!(
            written.unwrap(),
            PieceOutcome::Appended { received_bytes: 1 }
        );
        assert!(self.store.finish(&upload));
        upload
    }

    fn reports(&self) -> Vec<Value> {
        self.reports.0.lock().unwrap().clone()
    }
}

fn new_upload(device_id: &str, filename: &str, size_bytes: u64) -> NewUpload {
    NewUpload {
        device_id: device_id.to_owned(),
        project_id: "project-1".to_owned(),
        project_path: PROJECT.into(),
        filename: filename.to_owned(),
        size_bytes,
    }
}

/// Lets the threads that work on the disk finish too.
async fn rest() {
    for _ in 0..5 {
        settle().await;
        tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(1)))
            .await
            .unwrap();
    }
}

// ---------------------------------------------------------------- the names

/// The names libuv gives these answers.
#[test]
fn failures_have_the_names_node_gives_them() {
    let known: &[(i32, &str)] = if cfg!(windows) {
        &[
            (2, "ENOENT"),
            (4, "EMFILE"),
            (5, "EPERM"),
            (17, "EXDEV"),
            (32, "EBUSY"),
            (267, "ENOENT"),
            (1314, "EPERM"),
        ]
    } else {
        &[
            (1, "EPERM"),
            (2, "ENOENT"),
            (5, "EIO"),
            (9, "EBADF"),
            (13, "EACCES"),
            (18, "EXDEV"),
            (19, "ENODEV"),
            (23, "ENFILE"),
            (24, "EMFILE"),
        ]
    };
    for (number, name) in known {
        let error = io::Error::from_raw_os_error(*number);
        assert_eq!(system_code(&error), Some(*name), "{number}");
        // The disk words its errors, and the number stays the one of the system.
        let worded = kangentic_shared_domain::file_call::with_text(error, "w".to_owned());
        assert_eq!(system_code(&worded), Some(*name), "{number}");
    }
}

/// An error the program made itself has a kind and no number of the system.
#[test]
fn failures_without_a_number_are_named_by_their_kind() {
    for (kind, name) in [
        (io::ErrorKind::NotFound, Some("ENOENT")),
        (io::ErrorKind::NotADirectory, Some("ENOTDIR")),
        (io::ErrorKind::IsADirectory, Some("EISDIR")),
        (io::ErrorKind::PermissionDenied, Some("EACCES")),
        (io::ErrorKind::AlreadyExists, Some("EEXIST")),
        (io::ErrorKind::DirectoryNotEmpty, Some("ENOTEMPTY")),
        (io::ErrorKind::ResourceBusy, Some("EBUSY")),
        (io::ErrorKind::StorageFull, Some("ENOSPC")),
        (io::ErrorKind::QuotaExceeded, Some("EDQUOT")),
        (io::ErrorKind::ReadOnlyFilesystem, Some("EROFS")),
        (io::ErrorKind::InvalidFilename, Some("ENAMETOOLONG")),
        (io::ErrorKind::Other, None),
    ] {
        assert_eq!(system_code(&io::Error::from(kind)), name, "{kind:?}");
    }
}

#[test]
fn names() {
    for case in cases("stored-upload-name") {
        case.assert_returns(&stored_upload_name(&case.argument::<String>(0)));
    }
    for case in cases("upload-folder-name") {
        case.assert_returns(&upload_folder_name(
            case.argument(0),
            &case.argument::<String>(1),
        ));
    }
    for case in cases("parse-upload-folder-name") {
        let folder = parse_upload_folder_name(&case.argument::<String>(0));
        case.assert_returns(&folder.map(
            |folder| json!({ "begunAtMs": folder.begun_at_ms, "uploadId": folder.upload_id }),
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn the_name_shown_for_an_upload() {
    for case in cases("upload-display-name") {
        let world = World::new(&BTreeMap::new());
        let filename = case.argument::<String>(0);
        let begun = world.store.begin(new_upload("phone-1", &filename, 1)).await;
        let Ok(BeginOutcome::Begun(upload)) = begun else {
            panic!("{begun:?}");
        };
        case.assert_returns(&upload.facts.display_name);
    }
}

// ---------------------------------------------------------------- the store

fn shown(upload: &StagedUpload) -> Value {
    let facts = &upload.facts;
    let from_project = |path: &Path| key(path)[PROJECT.len() + 1..].to_owned();
    json!({
        "uploadId": facts.upload_id,
        "deviceId": facts.device_id,
        "projectId": facts.project_id,
        "displayName": facts.display_name,
        "mediaType": facts.media_type,
        "sizeBytes": facts.size_bytes,
        "receivedBytes": upload.received_bytes(),
        "finished": upload.is_finished(),
        "pastedAt": upload.pasted_at(),
        "folderPath": from_project(&facts.folder_path),
        "localPath": from_project(&facts.local_path),
    })
}

fn shown_piece(outcome: Result<PieceOutcome, UploadError>) -> Value {
    match outcome.unwrap() {
        PieceOutcome::Appended { received_bytes } => {
            json!({ "kind": "appended", "receivedBytes": received_bytes })
        }
        PieceOutcome::Repeat { received_bytes } => {
            json!({ "kind": "repeat", "receivedBytes": received_bytes })
        }
        PieceOutcome::OutOfOrder => json!({ "kind": "out-of-order" }),
        PieceOutcome::TooLarge => json!({ "kind": "too-large" }),
        PieceOutcome::Finished => json!({ "kind": "finished" }),
    }
}

fn shown_path(outcome: AgentPathOutcome) -> Value {
    match outcome {
        AgentPathOutcome::Path(path) => {
            json!({ "kind": "path", "agentPath": path.replace('\\', "/") })
        }
        AgentPathOutcome::NotOnHost { reason } => {
            json!({ "kind": "not-on-host", "reason": reason })
        }
    }
}

fn some(uploads: &[Arc<StagedUpload>], indexes: &Value) -> Vec<Arc<StagedUpload>> {
    let indexes: Vec<usize> = serde_json::from_value(indexes.clone()).unwrap();
    indexes
        .into_iter()
        .map(|index| Arc::clone(&uploads[index]))
        .collect()
}

fn resolve_finished(store: &UploadStore, uploads: &[Arc<StagedUpload>], step: &Step) -> Value {
    let ids = step.value(1).as_array().unwrap().iter().map(|id| match id {
        Value::String(id) => id.clone(),
        index => {
            let index = usize::try_from(index.as_u64().unwrap()).unwrap();
            uploads[index].facts.upload_id.clone()
        }
    });
    let ids: Vec<String> = ids.collect();
    match resolve_finished_uploads(store, &ids, step.text(2), step.text(3)) {
        Ok(resolved) => resolved
            .iter()
            .map(|upload| uploads.iter().position(|known| Arc::ptr_eq(known, upload)))
            .collect(),
        Err(refusal) => {
            json!({ "kind": "refused", "code": refusal.code().as_str(), "error": refusal.to_string() })
        }
    }
}

async fn run_step(world: &World, uploads: &mut Vec<Arc<StagedUpload>>, step: &Step) -> Value {
    let store = &world.store;
    let upload = || {
        let index = usize::try_from(step.number(1)).unwrap();
        Arc::clone(&uploads[index])
    };
    let bytes = |text: &str| text.as_bytes().to_vec();
    match step.name() {
        "begin" => {
            let size_bytes = u64::try_from(step.number(3)).unwrap();
            let new = new_upload(step.text(1), step.text(2), size_bytes);
            match store.begin(new).await.unwrap() {
                BeginOutcome::Begun(upload) => {
                    uploads.push(Arc::clone(&upload));
                    shown(&upload)
                }
                BeginOutcome::Limit => json!("limit"),
            }
        }
        "begin-together" => {
            let size_bytes = u64::try_from(step.number(2)).unwrap();
            let begins = (0..step.number(1))
                .map(|_| store.begin(new_upload("phone-1", "a.bin", size_bytes)));
            let outcomes = join_all(begins).await.into_iter();
            outcomes
                .map(|outcome| match outcome.unwrap() {
                    BeginOutcome::Begun(_) => "begun",
                    BeginOutcome::Limit => "limit",
                })
                .collect()
        }
        "piece" => {
            let offset = u64::try_from(step.number(2)).unwrap();
            shown_piece(
                store
                    .append_piece(&upload(), offset, bytes(step.text(3)))
                    .await,
            )
        }
        "pieces-together" => {
            let pieces: Vec<(u64, String)> = serde_json::from_value(step.value(2).clone()).unwrap();
            let pieces = pieces.iter();
            let writing =
                pieces.map(|(offset, text)| store.append_piece(&upload(), *offset, bytes(text)));
            join_all(writing)
                .await
                .into_iter()
                .map(shown_piece)
                .collect()
        }
        "piece-and-discard" => {
            let piece = store.append_piece(&upload(), 0, bytes("ab"));
            let discarded = store.discard(&upload().facts.upload_id, "phone-1").await;
            json!([shown_piece(piece.await), discarded])
        }
        "finish" => store.finish(&upload()).into(),
        "show" => shown(&upload()),
        "resolve" => {
            let found = store.resolve(
                &upload().facts.upload_id,
                step.text(2),
                step.value(3).as_str(),
            );
            found.is_some().into()
        }
        "resolve-finished" => resolve_finished(store, uploads, step),
        "agent-path" => shown_path(store.agent_path_for(&upload()).await),
        "paste" => {
            store.mark_pasted(&upload()).await;
            Value::Null
        }
        "discard" => {
            let upload = upload();
            let discarded = store.discard(&upload.facts.upload_id, step.text(2));
            discarded.await.into()
        }
        "consume" => {
            store.consume(&upload()).await;
            Value::Null
        }
        "holds" => {
            let upload = upload();
            let name = upload.facts.folder_path.file_name().unwrap();
            store.holds_folder(name.to_str().unwrap()).into()
        }
        "begin-storing" => store.begin_storing(&some(uploads, step.value(1))).into(),
        "end-storing" => {
            store.end_storing(&some(uploads, step.value(1)));
            Value::Null
        }
        "clear" => {
            store.clear();
            Value::Null
        }
        "lose-folder" => {
            world
                .disk
                .remove_folder(&upload().facts.folder_path)
                .unwrap();
            Value::Null
        }
        "wait" => {
            wait(step.number(1), HOUR).await;
            Value::Null
        }
        other => panic!("no step {other}"),
    }
}

#[tokio::test(start_paused = true)]
async fn the_store() {
    for case in cases("upload-store") {
        let world = World::new(case.files());
        let mut uploads = Vec::new();
        let mut answers = Vec::new();
        for step in steps(&case, 0) {
            answers.push(run_step(&world, &mut uploads, &step).await);
            rest().await;
        }
        case.assert_returns(&json!({ "answers": answers, "reports": world.reports() }));
        case.assert_files(&world.disk.all());
    }
}

#[tokio::test(start_paused = true)]
async fn a_begin_that_fails_takes_no_place() {
    let world = World::new(&BTreeMap::new());
    let blocker = Path::new(PROJECT).join(".kangentic");
    world.disk.put(&blocker, "not a folder");
    for _ in 0..8 {
        let begun = world.store.begin(new_upload("phone-1", "a.bin", 1)).await;
        assert!(matches!(begun, Err(UploadError::Disk(_))), "{begun:?}");
    }
    world.disk.remove_folder(&blocker).unwrap();
    world.begin(1).await;
}

#[tokio::test(start_paused = true)]
async fn a_piece_goes_over_what_a_failed_write_left() {
    let world = World::new(&BTreeMap::new());
    let upload = world.begin(4).await;
    let first = world.store.append_piece(&upload, 0, b"ab".to_vec()).await;
    assert_eq!(first.unwrap(), PieceOutcome::Appended { received_bytes: 2 });
    world.disk.put(&upload.facts.local_path, "abzz");
    let second = world.store.append_piece(&upload, 2, b"cd".to_vec()).await;
    assert_eq!(
        second.unwrap(),
        PieceOutcome::Appended { received_bytes: 4 }
    );
    assert_eq!(world.disk.read(&upload.facts.local_path).unwrap(), b"abcd");
}

#[tokio::test(start_paused = true)]
async fn a_piece_that_was_not_written_can_be_sent_again() {
    let world = World::new(&BTreeMap::new());
    let upload = world.begin(2).await;
    world.disk.remove_folder(&upload.facts.folder_path).unwrap();
    let together = join_all([
        world.store.append_piece(&upload, 0, b"ab".to_vec()),
        world.store.append_piece(&upload, 0, b"ab".to_vec()),
    ]);
    for failed in together.await {
        assert!(matches!(failed, Err(UploadError::Disk(_))), "{failed:?}");
    }
    assert_eq!(upload.received_bytes(), 0);
    world.disk.put(&upload.facts.local_path, "");
    let again = world.store.append_piece(&upload, 0, b"ab".to_vec()).await;
    assert_eq!(again.unwrap(), PieceOutcome::Appended { received_bytes: 2 });
}

#[tokio::test(start_paused = true)]
async fn a_folder_that_is_busy_is_deleted_a_little_later() {
    let world = World::new(&BTreeMap::new());
    let upload = world.begin(1).await;
    let started = tokio::time::Instant::now();
    world.disk.busy.store(3, Ordering::SeqCst);
    world.store.consume(&upload).await;
    assert!(!world.disk.has(&upload.facts.folder_path));
    assert_eq!(started.elapsed().as_millis() / 100, 12);
    assert!(world.reports().is_empty());

    let upload = world.begin(1).await;
    world.disk.busy.store(11, Ordering::SeqCst);
    world.store.consume(&upload).await;
    assert!(world.disk.has(&upload.facts.folder_path));
    let report = json!({ "code": "EBUSY", "tags": { "stage": "upload_remove" } });
    assert_eq!(world.reports(), [report]);
}

// ---------------------------------------------------------------- the copy to a host

#[tokio::test(start_paused = true)]
async fn a_host_gets_one_copy_at_finish() {
    let world = World::on_host();
    let upload = world.finished().await;
    assert!(world.store.finish(&upload));
    let asked = world.hosts.asked.lock().unwrap().clone();
    assert_eq!(asked, [(PROJECT.into(), upload.facts.local_path.clone())]);
    let path = world.store.agent_path_for(&upload).await;
    assert_eq!(path, AgentPathOutcome::Path("/host/a.bin".to_owned()));
    assert_eq!(world.hosts.copies_started(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_second_ask_waits_on_the_same_copy() {
    let world = World::on_host();
    let (done, copy) = oneshot::channel();
    world
        .hosts
        .copies
        .lock()
        .unwrap()
        .push_back(Copy::Later(copy));
    let upload = world.finished().await;
    for _ in 0..2 {
        let started = tokio::time::Instant::now();
        let outcome = world.store.agent_path_for(&upload).await;
        let reason = "the copy to the host did not finish in time".to_owned();
        assert_eq!(outcome, AgentPathOutcome::NotOnHost { reason });
        assert_eq!(started.elapsed().as_secs(), HOST_COPY_WAIT.as_secs());
    }
    done.send(()).unwrap();
    let path = world.store.agent_path_for(&upload).await;
    assert_eq!(path, AgentPathOutcome::Path("/host/a.bin".to_owned()));
    assert_eq!(world.hosts.copies_started(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_copy_that_failed_starts_again_on_the_next_ask() {
    let world = World::on_host();
    let copies = [
        Copy::Fails("the host is not connected"),
        Copy::Breaks("no scp"),
    ];
    world.hosts.copies.lock().unwrap().extend(copies);
    let upload = world.finished().await;
    for reason in ["the host is not connected", "no scp"] {
        let outcome = world.store.agent_path_for(&upload).await;
        let reason = reason.to_owned();
        assert_eq!(outcome, AgentPathOutcome::NotOnHost { reason });
    }
    let path = world.store.agent_path_for(&upload).await;
    assert_eq!(path, AgentPathOutcome::Path("/host/a.bin".to_owned()));
    assert_eq!(world.hosts.copies_started(), 3);
    // Only the copy that broke is a defect.
    let report = json!({ "code": null, "tags": { "stage": "upload_host_copy" } });
    assert_eq!(world.reports(), [report]);
}

#[tokio::test(start_paused = true)]
async fn a_folder_stays_until_the_copy_that_reads_it_is_done() {
    let world = World::on_host();
    let (done, copy) = oneshot::channel();
    world
        .hosts
        .copies
        .lock()
        .unwrap()
        .push_back(Copy::Later(copy));
    let upload = world.finished().await;
    assert!(
        world
            .store
            .discard(&upload.facts.upload_id, "phone-1")
            .await
    );
    let found = world
        .store
        .resolve(&upload.facts.upload_id, "phone-1", None);
    assert!(found.is_none());
    rest().await;
    assert!(world.disk.has(&upload.facts.folder_path));
    done.send(()).unwrap();
    rest().await;
    assert!(!world.disk.has(&upload.facts.folder_path));
}

// ---------------------------------------------------------------- the sweep

const ID_A: &str = "AAAAAAAAAAAAAAAAAAAAAA";
const ID_B: &str = "BBBBBBBBBBBBBBBBBBBBBB";

struct Owned;

impl VerifiedOwnership for Owned {
    fn project_path(&self) -> &Path {
        Path::new(PROJECT)
    }
}

/// Stands in for the parts of the app the sweep asks.
struct Outside {
    disk: Arc<Disk>,
    shutting_down: AtomicBool,
    stuck: Option<PathBuf>,
    /// The app begins to close while the first folder is deleted.
    closes_midway: bool,
}

impl SweepOutside for Outside {
    fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    fn delete_tree<'a>(&'a self, folder: &'a Path) -> DeletingTree<'a> {
        Box::pin(async move {
            if self.closes_midway {
                self.shutting_down.store(true, Ordering::SeqCst);
                return Ok(TreeDeletion::Stopped);
            }
            if self.stuck.as_deref() == Some(folder) {
                return Err(BoxError::from("the folder is held open"));
            }
            self.disk.remove_folder(folder)?;
            Ok(TreeDeletion::Deleted)
        })
    }
}

struct Sweep(Outside);

impl Sweep {
    fn new() -> Self {
        Self(Outside {
            disk: Arc::default(),
            shutting_down: AtomicBool::new(false),
            stuck: None,
            closes_midway: false,
        })
    }

    /// An upload's folder, with the time in its marker when it was pasted.
    fn folder(&self, begun_at: i64, id: &str, marker: Option<&str>) -> PathBuf {
        let root = Path::new(PROJECT).join(".kangentic").join("uploads");
        let folder = root.join(upload_folder_name(begun_at, id));
        self.0.disk.put(&folder.join("photo.jpg"), "bytes");
        if let Some(marker) = marker {
            self.0.disk.put(&folder.join(PASTED_MARKER), marker);
        }
        folder
    }

    async fn run(&self, holds_folder: impl Fn(&str) -> bool + Send) -> usize {
        let files = Arc::clone(&self.0.disk) as Arc<dyn UploadFiles>;
        sweep_expired_uploads(&Owned, START, holds_folder, &files, &self.0).await
    }

    fn has(&self, folder: &Path) -> bool {
        self.0.disk.has(folder)
    }
}

/// How long before [`START`], as the marker holds it.
fn marker(before_start_ms: i64) -> String {
    let time = jiff::Timestamp::from_millisecond(START - before_start_ms).unwrap();
    kangentic_shared_domain::js::to_iso_string(time)
}

#[tokio::test]
async fn an_unused_upload_goes_a_day_after_it_began() {
    let sweep = Sweep::new();
    let old = sweep.folder(START - UNUSED_UPLOAD_RETENTION_MS, ID_A, None);
    let young = sweep.folder(START - UNUSED_UPLOAD_RETENTION_MS + 1, ID_B, None);
    assert_eq!(sweep.run(|_| false).await, 1);
    assert!(!sweep.has(&old));
    assert!(sweep.has(&young));
}

#[tokio::test]
async fn a_pasted_upload_goes_a_week_after_its_paste() {
    let sweep = Sweep::new();
    let kept = marker(PASTED_UPLOAD_RETENTION_MS - 1);
    let kept = sweep.folder(START - 5 * UNUSED_UPLOAD_RETENTION_MS, ID_A, Some(&kept));
    let long_ago = format!("\n{} ", marker(PASTED_UPLOAD_RETENTION_MS));
    let long_ago = sweep.folder(
        START - 30 * UNUSED_UPLOAD_RETENTION_MS,
        ID_B,
        Some(&long_ago),
    );
    assert_eq!(sweep.run(|_| false).await, 1);
    assert!(sweep.has(&kept));
    assert!(!sweep.has(&long_ago));
}

#[tokio::test]
async fn a_marker_that_is_no_time_leaves_the_begin_time() {
    let sweep = Sweep::new();
    let old = sweep.folder(
        START - 2 * UNUSED_UPLOAD_RETENTION_MS,
        ID_A,
        Some("not a date"),
    );
    let young = sweep.folder(START - 60_000, ID_B, Some("not a date"));
    assert_eq!(sweep.run(|_| false).await, 1);
    assert!(!sweep.has(&old));
    assert!(sweep.has(&young));
}

#[tokio::test]
async fn the_sweep_leaves_what_the_store_holds_and_what_it_did_not_write() {
    let sweep = Sweep::new();
    let held = sweep.folder(START - 3 * UNUSED_UPLOAD_RETENTION_MS, ID_A, None);
    let by_hand = held.with_file_name("restore-me");
    sweep.0.disk.put(&by_hand.join("photo.jpg"), "bytes");
    let held_name = held.file_name().unwrap().to_str().unwrap();
    assert_eq!(sweep.run(|name| name == held_name).await, 0);
    assert!(sweep.has(&held));
    assert!(sweep.has(&by_hand));
}

#[tokio::test]
async fn the_sweep_ends_when_the_app_closes() {
    let sweep = Sweep::new();
    let old = sweep.folder(START - 2 * UNUSED_UPLOAD_RETENTION_MS, ID_A, None);
    sweep.0.shutting_down.store(true, Ordering::SeqCst);
    assert_eq!(sweep.run(|_| false).await, 0);
    assert!(sweep.has(&old));
}

#[tokio::test]
async fn the_sweep_ends_at_the_folder_the_app_closes_in() {
    let mut sweep = Sweep::new();
    let first = sweep.folder(START - 3 * UNUSED_UPLOAD_RETENTION_MS, ID_A, None);
    let second = sweep.folder(START - 2 * UNUSED_UPLOAD_RETENTION_MS, ID_B, None);
    sweep.0.closes_midway = true;
    assert_eq!(sweep.run(|_| false).await, 0);
    assert!(sweep.has(&first) && sweep.has(&second));
}

#[tokio::test]
async fn the_sweep_goes_on_past_a_folder_it_cannot_delete() {
    let mut sweep = Sweep::new();
    // The older time sorts first, so the stuck folder comes before the other.
    let stuck = sweep.folder(START - 3 * UNUSED_UPLOAD_RETENTION_MS, ID_A, None);
    let other = sweep.folder(START - 2 * UNUSED_UPLOAD_RETENTION_MS, ID_B, None);
    sweep.0.stuck = Some(stuck.clone());
    assert_eq!(sweep.run(|_| false).await, 1);
    assert!(sweep.has(&stuck));
    assert!(!sweep.has(&other));
}

#[tokio::test]
async fn a_project_no_phone_sent_a_file_to_has_nothing_to_sweep() {
    assert_eq!(Sweep::new().run(|_| false).await, 0);
}

#[tokio::test(start_paused = true)]
async fn the_store_and_the_sweep_read_the_same_folder_names() {
    let world = World::new(&BTreeMap::new());
    let upload = world.begin(1).await;
    let name = upload
        .facts
        .folder_path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    let folder = parse_upload_folder_name(name).unwrap();
    assert_eq!(folder.begun_at_ms, START);
    assert_eq!(folder.upload_id, upload.facts.upload_id);
}

// ---------------------------------------------------------------- the paste

/// The sessions and the store a paste asks, from the facts of a recorded case.
struct PasteWorld {
    facts: Value,
    permission_prompt: AtomicBool,
    paste_mode_off: AtomicBool,
    how: String,
    log: Arc<Mutex<Vec<Value>>>,
}

impl PasteWorld {
    fn new(facts: Value, how: &str) -> Self {
        Self {
            permission_prompt: AtomicBool::new(facts["permissionPrompt"] == true),
            paste_mode_off: AtomicBool::new(facts["bracketed"] == false),
            facts,
            how: how.to_owned(),
            log: Arc::default(),
        }
    }
}

impl PasteSessions for PasteWorld {
    fn permission_prompt_open(&self, _session_id: &str) -> bool {
        self.permission_prompt.load(Ordering::SeqCst)
    }

    fn bracketed_paste_mode(&self, _session_id: &str) -> Option<bool> {
        let off = self.paste_mode_off.load(Ordering::SeqCst);
        off.then_some(false)
            .or_else(|| self.facts["bracketed"].as_bool())
    }

    fn path_context(&self, _session_id: &str) -> Option<SessionPathContext> {
        let cli_target = self.facts.get("cliTarget").cloned();
        Some(SessionPathContext {
            shell: self.facts["shell"].as_str()?.to_owned(),
            cli_target: cli_target.map(|target| serde_json::from_value(target).unwrap()),
        })
    }

    fn pasted_images(&self, _session_id: &str) -> Option<PastedImageCapability> {
        let images = self
            .facts
            .get("images")
            .filter(|images| !images.is_null())?;
        Some(serde_json::from_value(images.clone()).unwrap())
    }

    fn place_from_stored(&self, target: &StoredCliTarget) -> Option<PastePlace> {
        match target {
            StoredCliTarget::StoredSshCliTarget(target) => Some(PastePlace::Ssh {
                shell_name: target.shell_name.clone(),
            }),
            StoredCliTarget::StoredWslCliTarget(target) => {
                (target.home_unc.is_some() && target.unc_root.is_some()).then_some(PastePlace::Wsl)
            }
        }
    }

    fn path_in_wsl(&self, local_path: &str, _target: &StoredCliTarget) -> String {
        convert_path_for_shell(local_path, "wsl", "win32")
    }

    fn paste_content(&self, session_id: &str, packets: Vec<String>) -> Pasting {
        let how = json!({ "bracketed": true, "source": "mobile-bridge" });
        let pasted = json!(["terminal", session_id, packets, how]);
        self.log.lock().unwrap().push(pasted);
        let fails = self.how == "fails";
        Box::pin(async move {
            if fails {
                Err("the terminal is gone".into())
            } else {
                Ok(())
            }
        })
    }
}

impl PastedUploads for PasteWorld {
    async fn agent_path_for(&self, upload: &StagedUpload) -> AgentPathOutcome {
        match self.facts["meanwhile"].as_str() {
            Some("prompt-opens") => self.permission_prompt.store(true, Ordering::SeqCst),
            Some("paste-mode-off") => self.paste_mode_off.store(true, Ordering::SeqCst),
            _ => {}
        }
        let elsewhere = &self.facts["agentPath"];
        if let Some(path) = elsewhere["agentPath"].as_str() {
            return AgentPathOutcome::Path(path.to_owned());
        }
        match elsewhere["reason"].as_str().map(str::to_owned) {
            Some(reason) => AgentPathOutcome::NotOnHost { reason },
            None => AgentPathOutcome::Path(upload.facts.local_path.to_str().unwrap().to_owned()),
        }
    }

    async fn mark_pasted(&self, upload: &StagedUpload) {
        let marked = json!(["marked", upload.facts.local_path]);
        self.log.lock().unwrap().push(marked);
    }
}

fn pasted_uploads(uploads: &[Value]) -> Vec<Arc<StagedUpload>> {
    let uploads = uploads.iter().map(|upload| {
        Arc::new(StagedUpload::new(UploadFacts {
            upload_id: "id".to_owned(),
            device_id: "phone-1".to_owned(),
            project_id: "project-1".to_owned(),
            project_path: PathBuf::new(),
            display_name: "x".to_owned(),
            media_type: upload["mediaType"].as_str().unwrap().to_owned(),
            size_bytes: 1,
            folder_path: PathBuf::new(),
            local_path: upload["localPath"].as_str().unwrap().into(),
        }))
    });
    uploads.collect()
}

fn shown_refusal(refusal: PasteRefusal) -> Value {
    match refusal {
        PasteRefusal::PasteModeOff => json!({ "kind": "paste-mode-off" }),
        PasteRefusal::PermissionPrompt => json!({ "kind": "permission-prompt" }),
        PasteRefusal::NotOnHost { reason } => json!({ "kind": "not-on-host", "reason": reason }),
    }
}

#[tokio::test]
async fn the_text_to_paste() {
    let platforms = [
        ("upload-packets-windows", Platform::Windows),
        ("upload-packets-posix", Platform::Linux),
    ];
    for (fixture, platform) in platforms {
        for case in cases(fixture) {
            let world = PasteWorld::new(case.argument(0), "terminal");
            let uploads = pasted_uploads(&case.argument::<Vec<Value>>(1));
            let packets =
                upload_packets_for_session(&world, &world, "session-1", &uploads, platform);
            case.assert_returns(&match packets.await {
                Ok(packets) => json!({ "kind": "packets", "packets": packets, "bracketed": true }),
                Err(refusal) => shown_refusal(refusal),
            });
        }
    }
}

#[tokio::test]
async fn a_paste() {
    for case in cases("paste-uploads") {
        let how = case.argument::<String>(2);
        let world = PasteWorld::new(case.argument(0), &how);
        let uploads = pasted_uploads(&case.argument::<Vec<Value>>(1));
        let log = Arc::clone(&world.log);
        let with_a_message = move |packets: Vec<String>| -> Pasting {
            log.lock().unwrap().push(json!(["message", packets, true]));
            Box::pin(async { Ok(()) })
        };
        let paste_text = (how == "with-a-message").then(|| Box::new(with_a_message) as _);
        let pasted =
            paste_uploads_into_session(&world, &world, "session-1", &uploads, paste_text).await;
        let log = world.log.lock().unwrap().clone();
        case.assert_returns(&match pasted {
            Ok(()) => json!({ "outcome": { "kind": "pasted" }, "log": log }),
            Err(PasteError::Refused(refusal)) => {
                json!({ "outcome": shown_refusal(refusal), "log": log })
            }
            Err(PasteError::Terminal(error)) => json!({ "threw": error.to_string(), "log": log }),
        });
    }
}

// ---------------------------------------------------------------- the disk

#[test]
fn this_computers_disk() {
    let temporary = tempfile::tempdir().unwrap();
    let folder = temporary.path().join("uploads").join("one");
    let file = folder.join("photo.jpg");
    let files = SystemFiles;
    assert!(files.names_in(&folder).is_err());
    assert!(files.write_at(&file, 0, b"ab").is_err());
    files.create_folder(&folder).unwrap();
    // A piece never makes the file, only `begin` does.
    assert!(files.write_at(&file, 0, b"ab").is_err());
    files.write(&file, "").unwrap();
    files.write_at(&file, 0, b"abzz").unwrap();
    files.write_at(&file, 2, b"c").unwrap();
    assert_eq!(files.read(&file).unwrap(), b"abcz");
    assert_eq!(files.names_in(&folder).unwrap(), ["photo.jpg"]);
    files.remove_folder(&folder).unwrap();
    assert!(!folder.exists());
    files.remove_folder(&folder).unwrap();
}
