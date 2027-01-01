//! The recordings play the original over a computer that answers from a script. The other cases are those of
//! `tests/unit/diff-service.test.ts` that need this computer's disk, and of the `diff-service-*-real-git` tests.

use super::*;
use crate::diff::line_count::line_count_client::{
    LineCountChild, LineCountEvent, StartLineCountWorker, StartedLineCountWorker,
};
use crate::diff::line_count::line_count_worker::{
    LineCountEntry, LineCountReply, LineCountRequest,
};
use crate::history::git_object_reader::GitObjectReadOptions;
use crate::process::remote_git::{
    RemoteAnswer, RemoteGitResult, RemoteGitUnavailableError, RemoteLineCount,
};
use crate::test_log::Log;
use crate::test_support::{
    FakeClock, FakeGit, Repository, ScriptedFiles, fake_git_over, printed, real_git_at,
};
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

const FOLDER: &str = "/work/app";

/// 2026-01-01, where the recordings hold the clock.
const NOW_MS: i64 = 1_767_225_600_000;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HostFile {
    text: String,
    bytes: Option<Vec<u8>>,
    size: Option<u64>,
    mtime_ms: f64,
    object_id: String,
}

impl HostFile {
    fn contents(&self) -> Vec<u8> {
        self.bytes
            .clone()
            .unwrap_or_else(|| self.text.clone().into_bytes())
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Script {
    git: HashMap<String, String>,
    down: Vec<String>,
    files: HashMap<String, HostFile>,
    objects: HashMap<String, HostFile>,
    lines: HashMap<String, i64>,
    counted: Option<usize>,
}

/// The computer the recordings were made against.
#[derive(Default)]
struct ScriptedHost {
    script: Mutex<Script>,
    asked: Mutex<Vec<String>>,
    /// A question that gets its answer only after another one was asked.
    held: Option<(&'static str, &'static str)>,
}

impl ScriptedHost {
    /// Notes the question now, and answers a moment later, as a computer far away does.
    fn answer<T: Send + 'static>(
        &self,
        question: String,
        read: impl FnOnce(&Script) -> T,
    ) -> RemoteAnswer<'_, T> {
        let script = self.script.lock().unwrap();
        let answer = if script.down.contains(&question) {
            let message = format!("The host did not answer: {question}");
            Err(RemoteGitUnavailableError::new(message, None).into())
        } else {
            Ok(read(&script))
        };
        let waits_for = self.held.filter(|(held, _)| *held == question);
        self.asked.lock().unwrap().push(question);
        Box::pin(async move {
            tokio::task::yield_now().await;
            while waits_for.is_some_and(|(_, other)| !self.was_asked(other)) {
                tokio::task::yield_now().await;
            }
            answer
        })
    }

    fn was_asked(&self, question: &str) -> bool {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .any(|asked| asked == question)
    }
}

impl RemoteGitRunner for ScriptedHost {
    fn run<'a>(
        &'a self,
        args: &'a [String],
        _: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        let line = args.join(" ");
        self.answer(line.clone(), |script| match script.git.get(&line) {
            Some(output) => RemoteGitResult {
                stdout: output.clone().into_bytes(),
                ..RemoteGitResult::default()
            },
            None => RemoteGitResult {
                code: 128,
                stdout: Vec::new(),
                stderr: "fatal: no".to_owned(),
            },
        })
    }

    fn read_object<'a>(
        &'a self,
        name: &'a str,
        options: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        let known = options.known_object_id.as_deref().unwrap_or("-");
        let question = format!("object {name} {known} {}", options.max_bytes);
        self.answer(question, |script| {
            let Some(held) = script.objects.get(name) else {
                return GitObjectRead::Missing;
            };
            let object_id = held.object_id.clone();
            match held.size {
                _ if object_id == known => GitObjectRead::Unchanged { object_id },
                Some(size) => GitObjectRead::TooLarge { object_id, size },
                None => GitObjectRead::Blob {
                    object_id,
                    bytes: held.contents(),
                },
            }
        })
    }

    fn read_working_file<'a>(
        &'a self,
        path: &'a str,
        limit: u64,
    ) -> RemoteAnswer<'a, RemoteWorkingFile> {
        self.answer(format!("file {path} {limit}"), |script| {
            match script.files.get(path) {
                None => RemoteWorkingFile::Missing,
                Some(held) => match held.size {
                    Some(size) => RemoteWorkingFile::TooLarge {
                        size,
                        mtime_ms: held.mtime_ms,
                    },
                    None => RemoteWorkingFile::Bytes {
                        bytes: held.contents(),
                        mtime_ms: held.mtime_ms,
                    },
                },
            }
        })
    }

    fn count_untracked<'a>(
        &'a self,
        paths: &'a [String],
    ) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        self.answer(format!("count {}", paths.join(" ")), |script| {
            let lines = paths
                .iter()
                .take(script.counted.unwrap_or(paths.len()))
                .map(|path| script.lines.get(path).copied().unwrap_or(0));
            lines
                .map(|lines| RemoteLineCount {
                    insertions: u64::try_from(lines).unwrap_or(0),
                    binary: lines < 0,
                })
                .collect()
        })
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        self.answer("fingerprint".to_owned(), |_| String::new())
    }
}

/// An input with the parts every step has.
fn input<T: DeserializeOwned>(given: &Value) -> T {
    let mut whole =
        json!({ "projectPath": FOLDER, "baseBranch": "main", "filePath": "a.ts", "status": "M" });
    for (name, value) in given.as_object().unwrap() {
        whole[name] = value.clone();
    }
    serde_json::from_value(whole).unwrap()
}

fn answer_of<T: Serialize>(answer: Result<T, GitError>) -> Value {
    match answer {
        Ok(answer) => serde_json::to_value(answer).unwrap(),
        Err(error) => json!({ "threw": error.to_string() }),
    }
}

async fn play(fixture: &str) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let fake = local(ScriptedFiles::holding(0, b""), no_worker());
        fake.clock.advance(NOW_MS);
        let host = Arc::new(ScriptedHost::default());
        *host.script.lock().unwrap() = case.argument(0);
        let runner = Arc::clone(&host);
        fake.git
            .set_remote_git_resolver(Some(Arc::new(move |directory| {
                (directory == FOLDER).then(|| Arc::clone(&runner) as Arc<dyn RemoteGitRunner>)
            })));
        let service = DiffService::new(fake.git.clone(), FOLDER);
        let mut answers = Vec::new();
        for (step, given) in case.argument::<Vec<(String, Value)>>(1) {
            let answer = match step.as_str() {
                "host" => {
                    *host.script.lock().unwrap() = serde_json::from_value(given).unwrap();
                    continue;
                }
                "files" => answer_of(service.get_diff_files(&input(&given)).await),
                "churn" => answer_of(service.get_churn_summary(given.as_str().unwrap()).await),
                "content" => answer_of(service.get_file_content(&input(&given)).await),
                "image" => answer_of(service.get_image_content(&input(&given)).await),
                _ => panic!("no step is called {step}"),
            };
            let mut asked = std::mem::take(&mut *host.asked.lock().unwrap());
            asked.sort();
            answers.push(json!({ "answer": answer, "asked": asked }));
        }
        case.assert_returns(&answers);
    }
}

#[tokio::test]
async fn lists_files_as_the_original() {
    play("diff-lists").await;
}

#[tokio::test]
async fn finds_the_fork_point_as_the_original() {
    play("diff-fork-points").await;
}

/// Without `origin/main` the local base is asked for while the start of the branch is still looked for.
#[tokio::test]
async fn asks_for_the_local_base_beside_the_start_of_the_branch() {
    let fake = local(ScriptedFiles::holding(0, b""), no_worker());
    let host = Arc::new(ScriptedHost {
        held: Some(("symbolic-ref -q --short HEAD", "merge-base main HEAD")),
        ..ScriptedHost::default()
    });
    let runner = Arc::clone(&host);
    fake.git.set_remote_git_resolver(Some(Arc::new(move |_| {
        Some(Arc::clone(&runner) as Arc<dyn RemoteGitRunner>)
    })));
    let service = DiffService::new(fake.git.clone(), FOLDER);
    let input = input(&json!({ "scope": "branch" }));
    // One after the other would wait for ever.
    let listed =
        tokio::time::timeout(Duration::from_secs(20), service.get_diff_files(&input)).await;
    assert!(listed.is_ok(), "{:?}", host.asked.lock().unwrap());
    assert!(host.was_asked("merge-base main HEAD"));
}

#[tokio::test]
async fn diffs_each_scope_as_the_original() {
    play("diff-scopes").await;
}

#[tokio::test]
async fn reads_text_as_the_original() {
    play("diff-contents").await;
}

#[tokio::test]
async fn reads_images_as_the_original() {
    play("diff-images").await;
}

fn local(files: ScriptedFiles, start: StartLineCountWorker) -> FakeGit {
    fake_git_over(Platform::Linux, Arc::new(files), start)
}

fn no_worker() -> StartLineCountWorker {
    Arc::new(|| Err(PlainError::new("the test has no worker")))
}

/// Lists the working tree of a folder on this computer with these untracked files and nothing else.
async fn list_untracked(fake: &FakeGit, paths: &[String]) -> Vec<(String, f64, bool)> {
    let status: String = paths.iter().map(|path| format!("?? {path}\0")).collect();
    for output in ["", "", status.as_str()] {
        fake.answer(printed(output));
    }
    let service = DiffService::new(fake.git.clone(), FOLDER);
    let listed = service
        .get_diff_files(&input(&json!({ "scope": "working" })))
        .await;
    let files = listed.unwrap().files.into_iter();
    files
        .map(|file| (file.path, file.insertions.get(), file.binary))
        .collect()
}

fn names(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("new/{index}.ts")).collect()
}

#[tokio::test]
async fn counts_new_files_here_and_reports_the_ones_it_could_not_read() {
    let files = ScriptedFiles::holding(6, b"a\nb\nc\n")
        .failing("held.txt", ScriptedFiles::busy())
        .failing("held2.txt", ScriptedFiles::busy())
        .failing("gone.txt", ScriptedFiles::gone());
    let fake = local(files, no_worker());
    let paths = ["a.ts", "held.txt", "held2.txt", "gone.txt"].map(str::to_owned);
    let listed = list_untracked(&fake, &paths).await;
    let expected = [3.0, 0.0, 0.0, 0.0];
    assert_eq!(
        listed.iter().map(|file| file.1).collect::<Vec<_>>(),
        expected
    );
    let report = "stage=untracked_count source=git_worktree error_name=Error errno=EBUSY syscall=open warning";
    assert_eq!(fake.reports.all(), [report]);
}

#[tokio::test]
async fn lists_a_very_large_set_of_new_files() {
    let fake = local(ScriptedFiles::holding(0, b""), no_worker());
    let paths = names(20_000);
    let listed = list_untracked(&fake, &paths).await;
    assert!(listed.iter().map(|file| &file.0).eq(&paths));
}

/// Answers every request at once: file number n has n lines, and the odd ones are no text.
struct CountingWorker {
    asked: Mutex<Vec<String>>,
    events: UnboundedSender<LineCountEvent>,
}

impl LineCountChild for CountingWorker {
    fn post(&self, request: LineCountRequest) {
        let LineCountRequest::Count { id, paths } = request else {
            return;
        };
        let entries = (0..paths.len() as u64).map(|index| LineCountEntry {
            insertions: index,
            binary: index % 2 == 1,
        });
        let entries = entries.collect();
        self.asked.lock().unwrap().extend(paths);
        let reply = LineCountReply::Result { id, entries };
        self.events.send(LineCountEvent::Message(reply)).unwrap();
    }

    fn kill(&self) {}
}

fn counting_worker() -> (
    StartLineCountWorker,
    Arc<Mutex<Option<Arc<CountingWorker>>>>,
) {
    let started = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&started);
    let start = move || {
        let (events, receiver) = unbounded_channel();
        let worker = Arc::new(CountingWorker {
            asked: Mutex::default(),
            events,
        });
        *slot.lock().unwrap() = Some(Arc::clone(&worker));
        Ok(StartedLineCountWorker {
            child: worker,
            events: receiver,
            stderr: None,
        })
    };
    (Arc::new(start), started)
}

#[tokio::test]
async fn leaves_many_new_bytes_to_the_worker() {
    const HALF: u64 = UNTRACKED_OFFLOAD_THRESHOLD_BYTES / 2;
    // At the threshold it still counts here.
    let (start, started) = counting_worker();
    let fake = local(ScriptedFiles::holding(HALF, b"x\n"), start);
    let listed = list_untracked(&fake, &names(2)).await;
    assert!(started.lock().unwrap().is_none());
    assert!(listed.iter().all(|file| file.1 == 1.0));

    // Over it the worker does, and every path keeps its own count.
    let listed = list_untracked(&fake, &names(3)).await;
    let worker = started.lock().unwrap().clone().unwrap();
    let absolute: Vec<String> = names(3)
        .iter()
        .map(|name| format!("{FOLDER}/{name}"))
        .collect();
    assert_eq!(*worker.asked.lock().unwrap(), absolute);
    let expected =
        [0_u8, 1, 2].map(|index| (format!("new/{index}.ts"), f64::from(index), index % 2 == 1));
    assert_eq!(listed, expected);
}

#[tokio::test]
async fn counts_here_when_the_worker_gives_nothing() {
    let files = ScriptedFiles::holding(UNTRACKED_OFFLOAD_THRESHOLD_BYTES + 1, b"x\ny\n");
    let fake = local(files, no_worker());
    let listed = list_untracked(&fake, &names(1)).await;
    assert_eq!(listed, [("new/0.ts".to_owned(), 2.0, false)]);
}

#[tokio::test]
async fn looks_at_no_more_files_than_the_threshold_takes() {
    let (start, _started) = counting_worker();
    let files = Arc::new(ScriptedFiles::holding(100 * 1024, b""));
    let fake = fake_git_over(Platform::Linux, Arc::clone(&files) as _, start);
    list_untracked(&fake, &names(5_000)).await;
    // 21 files are over 2 MB. The ones being looked at then are looked at too, and the folder itself.
    assert!(
        files.looks() <= 21 + LINE_COUNT_CONCURRENCY + 1,
        "{}",
        files.looks()
    );
}

fn milliseconds_now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

/// Diffs of a real repository.
struct Checkout {
    repository: Repository,
    clock: Arc<FakeClock>,
    service: DiffService,
}

impl Checkout {
    fn new() -> Self {
        let repository = Repository::new();
        let clock = Arc::new(FakeClock::default());
        clock.advance(milliseconds_now());
        let git = real_git_at(Arc::clone(&clock));
        let service = DiffService::new(git, repository.path());
        Self {
            repository,
            clock,
            service,
        }
    }

    /// An input about this repository.
    fn input<T: DeserializeOwned>(&self, mut given: Value) -> T {
        given["projectPath"] = json!(self.repository.path());
        input(&given)
    }

    /// Each file as its path, its status, and the lines it gained and lost, and the total of both.
    async fn list(&self, given: Value) -> (Vec<String>, (f64, f64)) {
        let listed = self
            .service
            .get_diff_files(&self.input(given))
            .await
            .unwrap();
        let mut files: Vec<String> = listed
            .files
            .iter()
            .map(|file| {
                let old_path = file.old_path.as_ref().map(|path| format!(" from {path}"));
                let old_path = old_path.unwrap_or_default();
                format!(
                    "{} {}{old_path} +{} -{}",
                    file.status, file.path, file.insertions, file.deletions
                )
            })
            .collect();
        files.sort();
        let totals = (listed.total_insertions.get(), listed.total_deletions.get());
        (files, totals)
    }

    async fn sides(&self, given: Value) -> (String, String) {
        let read = self
            .service
            .get_file_content(&self.input(given))
            .await
            .unwrap();
        (read.original, read.modified)
    }

    async fn images(&self, given: Value) -> (GitImageSide, GitImageSide) {
        let read = self
            .service
            .get_image_content(&self.input(given))
            .await
            .unwrap();
        (read.original.unwrap(), read.modified.unwrap())
    }

    fn commit_all(&self, message: &str) -> String {
        self.repository.commit(message);
        self.repository
            .git(&["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    }

    /// Writes a file that is ten minutes old, and gives its time as the disk keeps it.
    fn write_settled(&self, path: &str, contents: &[u8]) {
        self.repository.write(path, contents);
        let file = std::fs::File::options()
            .write(true)
            .open(self.repository.at(path))
            .unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(600))
            .unwrap();
    }
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn diffs_a_repository_from_before_its_first_commit() {
    let checkout = Checkout::new();
    checkout.repository.write("notes.txt", b"one\ntwo\n");
    let listed = async || checkout.list(json!({})).await;
    assert_eq!(
        listed().await,
        (vec!["U notes.txt +2 -0".to_owned()], (2.0, 0.0))
    );
    let churn = checkout.service.get_churn_summary("main").await.unwrap();
    assert_eq!(
        serde_json::to_value(churn).unwrap(),
        json!({ "linesAdded": 2, "linesRemoved": 0, "filesChanged": 1 })
    );
    checkout.repository.git(&["add", "notes.txt"]);
    assert_eq!(
        listed().await,
        (vec!["A notes.txt +2 -0".to_owned()], (2.0, 0.0))
    );
    checkout.commit_all("initial");
    assert_eq!(listed().await, (Vec::new(), (0.0, 0.0)));
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn reads_paths_git_quotes() {
    let (in_folder, by_name) = ("docs/中文目录/readme.md", "说明.txt");
    let checkout = Checkout::new();
    for (path, contents) in [(in_folder, "one\n"), (by_name, "alpha\n")] {
        checkout.repository.write(path, contents.as_bytes());
    }
    checkout.commit_all("add the files");
    for (path, contents) in [(in_folder, "one\ntwo\n"), (by_name, "alpha\nbeta\n")] {
        checkout.repository.write(path, contents.as_bytes());
    }
    let expected = [in_folder, by_name].map(|path| format!("M {path} +1 -0"));
    assert_eq!(
        checkout.list(json!({ "scope": "branch" })).await.0,
        expected
    );
    let sides = checkout.sides(json!({ "filePath": in_folder })).await;
    assert_eq!(sides, ("one\n".to_owned(), "one\ntwo\n".to_owned()));
    let sides = checkout.sides(json!({ "filePath": by_name })).await;
    assert_eq!(sides, ("alpha\n".to_owned(), "alpha\nbeta\n".to_owned()));
}

/// A branch that was made on another branch shows its own work, as long as git knows where it was made.
// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn shows_a_branch_from_where_it_was_made() {
    let mut checkout = Checkout::new();
    let repository = &checkout.repository;
    repository.commit_file("base");
    repository.git(&["checkout", "-q", "-b", "develop"]);
    repository.commit_file("theirs");
    repository.git(&["checkout", "-q", "-b", "größe/日本"]);
    repository.write("it's a größe.txt", b"mine\n");
    repository.git(&["add", "-A"]);
    let mine = "A it's a größe.txt +1 -0".to_owned();
    for scope in ["branch", "staged"] {
        let (files, _) = checkout.list(json!({ "scope": scope })).await;
        assert_eq!(files, std::slice::from_ref(&mine), "{scope}");
    }

    // With no branch git cannot tell, and all since `main` counts.
    checkout.repository.git(&["checkout", "-q", "--detach"]);
    let git = real_git_at(Arc::clone(&checkout.clock));
    checkout.service = DiffService::new(git, checkout.repository.path());
    let (files, _) = checkout.list(json!({ "scope": "branch" })).await;
    assert_eq!(files, [mine, "A theirs.txt +1 -0".to_owned()]);

    // A commit that is gone is a failure, and not a commit with no files.
    let lost = checkout.input(json!({ "commitOid": "1".repeat(40) }));
    assert!(checkout.service.get_diff_files(&lost).await.is_err());
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn reads_a_range_from_its_commits_and_not_from_the_disk() {
    let checkout = Checkout::new();
    let repository = &checkout.repository;
    repository.write("src/app.ts", b"one\ntwo\nthree\n");
    repository.write("docs/old-name.md", b"unchanged text\n");
    repository.write("img/a.png", b"\x89PNG\0before");
    let root = checkout.commit_all("root");
    repository.write("src/app.ts", b"one\nTWO\nthree\nfour\n");
    let first = checkout.commit_all("first");
    repository.write("src/new.ts", b"added\n");
    repository.write("img/a.png", b"\x89PNG\0after");
    repository.git(&["mv", "docs/old-name.md", "docs/new-name.md"]);
    let last = checkout.commit_all("second");
    repository.write("src/app.ts", b"something else\n");
    repository.write("img/a.png", b"\x89PNG\0later");
    repository.write("scratch/untracked.txt", b"not committed\n");

    let range = json!({ "base": root, "head": last });
    let (files, totals) = checkout.list(json!({ "range": range })).await;
    let expected = [
        "A src/new.ts +1 -0",
        "M img/a.png +0 -0",
        "M src/app.ts +2 -1",
        "R docs/new-name.md from docs/old-name.md +0 -0",
    ];
    assert_eq!(
        (files.as_slice(), totals),
        (&expected.map(str::to_owned)[..], (3.0, 1.0))
    );
    let sides = checkout
        .sides(json!({ "range": range, "filePath": "src/app.ts" }))
        .await;
    assert_eq!(
        sides,
        (
            "one\ntwo\nthree\n".to_owned(),
            "one\nTWO\nthree\nfour\n".to_owned()
        )
    );
    let renamed = json!({ "range": range, "filePath": "docs/new-name.md", "oldPath": "docs/old-name.md", "status": "R" });
    let text = "unchanged text\n".to_owned();
    assert_eq!(checkout.sides(renamed).await, (text.clone(), text));

    // The empty tree is a base like any other, and a commit's own diff has its fingerprints.
    let from_nothing = json!({ "base": EMPTY_TREE_HASH, "head": first });
    let (files, _) = checkout.list(json!({ "range": from_nothing })).await;
    assert!(
        files.len() == 3 && files.iter().all(|file| file.starts_with("A ")),
        "{files:?}"
    );
    let blob = |commit: &str| {
        let id = repository.git(&["rev-parse", &format!("{commit}:img/a.png")]);
        format!("blob:{}", id.trim())
    };
    let bytes = |bytes: &[u8], fingerprint: String| side_from_bytes(bytes.to_vec(), fingerprint);
    let of_commit = json!({ "commitOid": last, "filePath": "img/a.png" });
    let expected = (
        bytes(b"\x89PNG\0before", blob(&first)),
        bytes(b"\x89PNG\0after", blob(&last)),
    );
    assert_eq!(checkout.images(of_commit.clone()).await, expected);
    let mut again = of_commit;
    again["knownFingerprints"] = json!({ "original": blob(&first), "modified": blob(&last) });
    let unchanged = |fingerprint| GitImageSide::Unchanged { fingerprint };
    assert_eq!(
        checkout.images(again).await,
        (unchanged(blob(&first)), unchanged(blob(&last)))
    );
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn reads_an_image_on_the_disk_again_only_when_it_may_have_changed() {
    let checkout = Checkout::new();
    let path = "img/a.png";
    checkout.write_settled(path, b"\x89PNG\0before");
    checkout.commit_all("add the image");
    checkout.write_settled(path, b"\x89PNG\0after");
    let working = |modified: Option<&str>| json!({ "filePath": path, "scope": "working", "knownFingerprints": { "modified": modified } });
    let (_, first) = checkout.images(working(None)).await;
    let GitImageSide::Bytes {
        bytes, fingerprint, ..
    } = first
    else {
        panic!("{first:?}");
    };
    assert_eq!(bytes.0, b"\x89PNG\0after");
    // The time is the one the disk has, in milliseconds.
    let modified = std::fs::metadata(checkout.repository.at(path))
        .unwrap()
        .modified()
        .unwrap();
    let milliseconds = modified
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
        .to_string();
    assert!(
        fingerprint.starts_with(&format!("file:10:{milliseconds}")),
        "{fingerprint}"
    );
    let (_, second) = checkout.images(working(Some(&fingerprint))).await;
    assert_eq!(
        second,
        GitImageSide::Unchanged {
            fingerprint: fingerprint.clone()
        }
    );

    // As if it had been written half a second ago.
    let written = i64::try_from(modified.duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();
    checkout.clock.set(written + 500);
    let (_, recent) = checkout.images(working(Some(&fingerprint))).await;
    let racy = format!("{fingerprint}{RACY_FINGERPRINT_SUFFIX}");
    assert_eq!(
        recent,
        side_from_bytes(b"\x89PNG\0after".to_vec(), racy.clone())
    );
    // Once the time has passed, that fingerprint is worth nothing.
    checkout.clock.set(written + 10_000);
    let (_, settled) = checkout.images(working(Some(&racy))).await;
    assert_eq!(
        settled,
        side_from_bytes(b"\x89PNG\0after".to_vec(), fingerprint)
    );

    // A folder and a lost file have no picture and no text.
    for missing in ["img", "img/none.png"] {
        let asked = json!({ "filePath": missing, "scope": "working", "status": "M" });
        assert_eq!(
            checkout.images(asked.clone()).await,
            (GitImageSide::Unreadable, GitImageSide::Unreadable)
        );
        assert_eq!(checkout.sides(asked).await.1, "");
    }
}

// runs-here: it starts only git, in repositories of its own.
#[tokio::test]
async fn reads_the_working_side_from_the_worktree() {
    let checkout = Checkout::new();
    checkout.repository.write("a.png", b"here");
    checkout.commit_all("one");
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("a.png"), b"elsewhere").unwrap();
    let worktree_path = elsewhere.path().to_str().unwrap();
    let asked = json!({ "filePath": "a.png", "scope": "working", "worktreePath": worktree_path });
    assert_eq!(checkout.sides(asked.clone()).await.1, "elsewhere");
    let (_, image) = checkout.images(asked).await;
    let GitImageSide::Bytes { bytes, .. } = image else {
        panic!("{image:?}");
    };
    assert_eq!(bytes.0, b"elsewhere");
}

#[tokio::test]
async fn reads_no_picture_over_the_cap() {
    let of_size = async |size: u64| {
        let fake = local(ScriptedFiles::holding(size, b"\x89PNG"), no_worker());
        fake.clock.advance(NOW_MS);
        let service = DiffService::new(fake.git.clone(), FOLDER);
        let given = json!({ "filePath": "a.png", "scope": "working", "status": "A" });
        service
            .get_image_content(&input(&given))
            .await
            .unwrap()
            .modified
    };
    let fingerprint = |size: u64| format!("file:{size}:0");
    let cap = IMAGE_PREVIEW_MAX_BYTES;
    let whole = side_from_bytes(b"\x89PNG".to_vec(), fingerprint(cap));
    assert_eq!(of_size(cap).await, Some(whole));
    let too_large = GitImageSide::TooLarge {
        size: (cap + 1).into(),
        fingerprint: fingerprint(cap + 1),
    };
    assert_eq!(of_size(cap + 1).await, Some(too_large));
}

/// A pipe would hold a read for ever, so only a file is read. This disk reads everything.
#[tokio::test]
async fn reads_nothing_that_is_no_file() {
    let fake = local(ScriptedFiles::holding(4, b"text"), no_worker());
    let service = DiffService::new(fake.git.clone(), FOLDER);
    for (path, text, is_read) in [("pipe", "", false), ("file.txt", "text", true)] {
        let given = json!({ "filePath": path, "scope": "working", "status": "A" });
        let content = service.get_file_content(&input(&given)).await.unwrap();
        assert_eq!(content.modified, text);
        let image = service.get_image_content(&input(&given)).await.unwrap();
        assert_eq!(
            image.modified != Some(GitImageSide::Unreadable),
            is_read,
            "{path}"
        );
    }
}

/// The folder itself is looked at first, and its loss is not an empty side.
#[tokio::test]
async fn fails_without_the_folder() {
    let checkout = Checkout::new();
    let gone = checkout.repository.at("no-such-folder");
    let service = DiffService::new(real_git_at(Arc::clone(&checkout.clock)), gone);
    let content = service.get_file_content(&input(&json!({}))).await;
    assert!(matches!(content, Err(GitError::DirectoryMissing(_))));
    let image = service.get_image_content(&input(&json!({}))).await;
    assert!(matches!(image, Err(GitError::DirectoryMissing(_))));
}

/// A folder with no repository around it, or a file that somebody holds, is a side nobody can show.
// runs-here: it starts only git, in a folder of its own.
#[tokio::test]
async fn a_picture_that_cannot_be_read_is_said_to_be_so() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap();
    let service = DiffService::new(real_git_at(Arc::default()), path);
    let given = json!({ "filePath": "a.png", "scope": "working", "status": "D" });
    let log = Log::listen();
    let image = service.get_image_content(&input(&given)).await.unwrap();
    assert_eq!(image.original, Some(GitImageSide::Unreadable));
    let refused = "git cat-file exited with 128 before it answered: fatal";
    log.assert_has(&format!(
        "WARN [DIFF] Could not read an image side: {refused}"
    ));

    let held = ScriptedFiles::holding(4, b"\x89PNG").failing("a.png", ScriptedFiles::busy());
    let fake = local(held, no_worker());
    let service = DiffService::new(fake.git.clone(), FOLDER);
    let given = json!({ "filePath": "a.png", "scope": "working", "status": "A" });
    let image = service.get_image_content(&input(&given)).await.unwrap();
    assert_eq!(image.modified, Some(GitImageSide::Unreadable));
    let held = "EBUSY: resource busy or locked, open ";
    log.assert_has(&format!("WARN [DIFF] Could not read an image side: {held}"));
}
