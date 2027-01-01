//! The links of an account folder, from the original's own tests: `account-folder.test.ts`,
//! `account-folder-provisioning.test.ts` and `account-folder-write-source.test.ts`. The recorder has no links, so
//! these run on folders of their own in the system's temporary one.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use kangentic_accounts::homes::folder::{
    AccountFolderProblemCode, AccountFolderReport, AccountFolders, ExistingFolderRefusal,
    FolderDisk, FolderError, FolderHost, KnownHomes, LinkTargetClass, ProvisionInput,
    UserOwnedShape, WritePrivateJson, check_existing_folder, is_inside_or_same,
};
use kangentic_accounts::homes::home_record::HOME_RECORD_FILE;
use kangentic_accounts::homes::inherited_home::{HomeVariables, InheritedHomes};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files, SystemFiles};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::{
    CopyFile, DeriveJson, HardlinkHolds, JsonRecord, SharedEntry, SharedHow,
};
use kangentic_config::outside::{Later, OpenReads};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::{Notify, Semaphore};

use crate::folder::{JsonOn, NothingRead, Recorded};
use crate::lock;

/// The real disk, which fails the calls it is told to.
#[derive(Default)]
struct Disk {
    /// The call, and the path it is about. For a rename that is the new path.
    refused: Mutex<Vec<(&'static str, String)>>,
    /// Put before the path a link names.
    link_prefix: Mutex<&'static str>,
    /// A path, how many more looks at it are answered as the disk has it, and what becomes of the one after.
    changes: Mutex<Vec<(String, usize, Change)>>,
}

/// What another program does to a path between two looks at it.
#[derive(Clone, Copy)]
enum Change {
    /// The path is removed.
    Gone,
    /// The path cannot be asked about.
    Held,
}

impl Disk {
    fn refuse(&self, call: &'static str, path: &str) {
        lock(&self.refused).push((call, path.to_owned()));
    }

    fn refuse_nothing(&self) {
        lock(&self.refused).clear();
    }

    fn change_after(&self, looks: usize, path: &str, change: Change) {
        lock(&self.changes).push((path.to_owned(), looks, change));
    }

    fn look(&self, path: &str) -> io::Result<()> {
        let mut changes = lock(&self.changes);
        let Some((_, looks, change)) = changes.iter_mut().find(|(about, ..)| about == path) else {
            return Ok(());
        };
        if *looks > 0 {
            *looks -= 1;
            return Ok(());
        }
        match change {
            Change::Gone => {
                // Only a file or a link, which this removes without what it leads to.
                SystemFiles
                    .remove_file(path)
                    .or_else(|_| SystemFiles.remove_directory(path))
                    .ok();
                Err(io::ErrorKind::NotFound.into())
            }
            Change::Held => Err(io::Error::other("resource busy")),
        }
    }

    fn ask(&self, call: &'static str, path: &str) -> io::Result<()> {
        let refused = lock(&self.refused);
        if refused
            .iter()
            .any(|(name, about)| *name == call && about == path)
        {
            return Err(io::Error::other("resource busy"));
        }
        Ok(())
    }
}

impl Files for Disk {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        SystemFiles.stat(path)
    }
    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.ask("lstat", path)?;
        self.look(path)?;
        SystemFiles.link_stat(path)
    }
    fn real_path(&self, path: &str) -> io::Result<String> {
        SystemFiles.real_path(path)
    }
    fn identity(&self, path: &str) -> io::Result<FileIdentity> {
        let mut identity = SystemFiles.identity(path)?;
        if self.ask("same disk", path).is_err() {
            identity.device += 1;
        }
        Ok(identity)
    }
    fn is_executable(&self, path: &str) -> bool {
        SystemFiles.is_executable(path)
    }
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        SystemFiles.read(path)
    }
    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        SystemFiles.read_start(path, length)
    }
    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        SystemFiles.names_in(directory)
    }
    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        SystemFiles.write(path, contents)
    }
    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        SystemFiles.copy(from, to)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.ask("rename from", from)?;
        self.ask("rename", to)?;
        SystemFiles.rename(from, to)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.ask("remove", path)?;
        SystemFiles.remove_file(path)
    }
    fn remove_directory(&self, path: &str) -> io::Result<()> {
        self.ask("remove", path)?;
        SystemFiles.remove_directory(path)
    }
    fn remove_tree(&self, path: &str) -> io::Result<()> {
        SystemFiles.remove_tree(path)
    }
    fn create_directories(&self, path: &str) -> io::Result<()> {
        self.ask("mkdir", path)?;
        SystemFiles.create_directories(path)
    }
    fn create_private_directory(&self, path: &str) -> io::Result<()> {
        self.ask("mkdir", path)?;
        SystemFiles.create_private_directory(path)
    }
    fn make_private(&self, directory: &str) -> io::Result<()> {
        SystemFiles.make_private(directory)
    }
    fn create_temp_directory(&self, prefix: &str) -> io::Result<String> {
        SystemFiles.create_temp_directory(prefix)
    }
}

impl FolderDisk for Disk {
    fn create_private_directories(&self, path: &str) -> io::Result<()> {
        SystemFiles.create_private_directories(path)
    }
    fn create_new_directory(&self, path: &str) -> io::Result<()> {
        SystemFiles.create_new_directory(path)
    }
    fn write_private(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        SystemFiles.write_private(path, contents)
    }
    fn append_private(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        SystemFiles.append_private(path, contents)
    }
    fn link_directory(&self, target: &str, link: &str) -> io::Result<()> {
        self.ask("link", link)?;
        SystemFiles.link_directory(target, link)
    }
    fn hard_link(&self, file: &str, link: &str) -> io::Result<()> {
        self.ask("link", link)?;
        SystemFiles.hard_link(file, link)
    }
    fn read_link(&self, link: &str) -> io::Result<String> {
        let target = SystemFiles.read_link(link)?;
        Ok(format!("{}{target}", lock(&self.link_prefix)))
    }
}

/// Writes JSON, and keeps the source of each write. It refuses the files it is told to.
struct Writer {
    json: JsonOn<Disk>,
    sources: Mutex<Vec<(String, String)>>,
    refused: Mutex<Option<String>>,
}

impl WritePrivateJson for Writer {
    fn write_private_json(&self, path: &str, value: &Value, source: &str) -> bool {
        lock(&self.sources).push((name_of(path), source.to_owned()));
        lock(&self.refused).as_deref() != Some(path)
            && self.json.write_private_json(path, value, source)
    }
}

fn name_of(path: &str) -> String {
    Platform::current().basename(path).to_owned()
}

struct Bench {
    _temporary: TempDir,
    root: String,
    disk: Arc<Disk>,
    writer: Arc<Writer>,
    folders: AccountFolders,
}

fn bench_with(open_reads: Arc<dyn OpenReads>, environment: Environment) -> Bench {
    let temporary = tempfile::tempdir().unwrap();
    let root = SystemFiles
        .real_path(temporary.path().to_str().unwrap())
        .unwrap();
    let disk = Arc::new(Disk::default());
    let writer = Arc::new(Writer {
        json: JsonOn(disk.clone()),
        sources: Mutex::default(),
        refused: Mutex::default(),
    });
    let host = FolderHost {
        disk: disk.clone(),
        writer: writer.clone(),
        open_reads,
        clock: Arc::new(Recorded),
        platform: Platform::current(),
        environment,
        temp_folder: Platform::current().join(&[&root, "tmp"]),
        home_folder: Platform::current().join(&[&root, "user"]),
    };
    let folders = AccountFolders::new(host, tokio::runtime::Handle::current());
    let bench = Bench {
        _temporary: temporary,
        root,
        disk,
        writer,
        folders,
    };
    bench.make_folder("home");
    bench
}

fn bench() -> Bench {
    bench_with(Arc::new(NothingRead), Environment::new())
}

/// The account's folder, below the bench's own.
const ACCOUNT: &str = "accounts/claude/2";

impl Bench {
    fn path(&self, inside: &str) -> String {
        let parts: Vec<&str> = std::iter::once(self.root.as_str())
            .chain(inside.split('/'))
            .collect();
        Platform::current().join(&parts)
    }

    fn make_folder(&self, inside: &str) {
        SystemFiles.create_directories(&self.path(inside)).unwrap();
    }

    fn write(&self, inside: &str, text: &str) {
        let path = self.path(inside);
        SystemFiles
            .create_directories(&Platform::current().dirname(&path))
            .unwrap();
        SystemFiles.write(&path, text.as_bytes()).unwrap();
    }

    fn read(&self, inside: &str) -> String {
        SystemFiles.read_text(&self.path(inside)).unwrap()
    }

    fn read_json(&self, inside: &str) -> Value {
        serde_json::from_str(&self.read(inside)).unwrap()
    }

    fn exists(&self, inside: &str) -> bool {
        SystemFiles.exists(&self.path(inside))
    }

    fn remove(&self, inside: &str) {
        SystemFiles.remove_tree(&self.path(inside)).unwrap();
    }

    fn names_in(&self, inside: &str) -> Vec<String> {
        SystemFiles.names_in(&self.path(inside)).unwrap()
    }

    /// Links `link` to a folder, which is made when it is not there.
    fn link(&self, target: &str, link: &str) {
        self.make_folder(target);
        let link = self.path(link);
        SystemFiles
            .create_directories(&Platform::current().dirname(&link))
            .unwrap();
        SystemFiles
            .link_directory(&self.path(target), &link)
            .unwrap();
    }

    fn kind(&self, inside: &str) -> EntryKind {
        SystemFiles.link_stat(&self.path(inside)).unwrap().kind
    }

    /// Whether `link` is a link to `target`.
    fn leads_to(&self, link: &str, target: &str) -> bool {
        let real = |inside| SystemFiles.real_path(&self.path(inside)).unwrap();
        self.kind(link) == EntryKind::Link && real(link) == real(target)
    }

    /// Every file below a folder, with its text.
    fn snapshot(&self, inside: &str) -> BTreeMap<String, String> {
        let mut files = BTreeMap::new();
        for name in self.names_in(inside) {
            let path = format!("{inside}/{name}");
            match self.kind(&path) {
                EntryKind::Directory => files.extend(self.snapshot(&path)),
                EntryKind::File => drop(files.insert(path.clone(), self.read(&path))),
                _ => {}
            }
        }
        files
    }

    /// The name of what was moved aside from an entry of the account.
    fn aside(&self, name: &str) -> Option<String> {
        let start = format!("{name}.kangentic-kept-");
        let mut names = self.names_in(ACCOUNT).into_iter();
        names.find(|name| name.starts_with(&start))
    }

    fn known(&self, builtin_home: Option<&str>) -> KnownHomes {
        KnownHomes {
            builtin_home: builtin_home.map(|home| self.path(home)),
            accounts_root: Some(self.path("accounts")),
        }
    }

    fn input(
        &self,
        home: &str,
        entries: &[SharedEntry],
        known_homes: KnownHomes,
    ) -> ProvisionInput {
        ProvisionInput {
            account_folder: self.path(ACCOUNT),
            default_home: self.path(home),
            entries: entries.to_vec(),
            account_data_subfolder: None,
            known_homes,
        }
    }

    async fn provision_with(
        &self,
        home: &str,
        entries: &[SharedEntry],
        known_homes: KnownHomes,
    ) -> AccountFolderReport {
        let input = self.input(home, entries, known_homes);
        self.folders.provision(input).await.unwrap()
    }

    async fn provision(&self, entries: &[SharedEntry]) -> AccountFolderReport {
        self.provision_with("home", entries, KnownHomes::default())
            .await
    }

    fn recorded_home(&self) -> Value {
        let record = format!("{ACCOUNT}/{HOME_RECORD_FILE}");
        if self.exists(&record) {
            self.read_json(&record)["linkedHome"].clone()
        } else {
            Value::Null
        }
    }
}

fn entry(name: &str, how: SharedHow) -> SharedEntry {
    SharedEntry {
        name: name.to_owned(),
        how,
    }
}

fn linked(name: &str, conversation_bearing: bool) -> SharedEntry {
    let how = SharedHow::LinkDir {
        conversation_bearing,
        only_on: None,
    };
    entry(name, how)
}

fn projects() -> SharedEntry {
    linked("projects", true)
}

fn plans() -> SharedEntry {
    entry("plans", SharedHow::OwnDir)
}

fn history() -> SharedEntry {
    let holds = HardlinkHolds::PromptHistory;
    entry("history.jsonl", SharedHow::HardlinkFile { holds })
}

fn copied(name: &str, required: bool, report_replaced: bool) -> SharedEntry {
    entry(
        name,
        SharedHow::CopyFile(CopyFile {
            required,
            report_replaced,
            transform: None,
        }),
    )
}

fn imported(name: &str) -> SharedEntry {
    let line = format!("@home/{name}\n");
    entry(name, SharedHow::Text(Arc::new(move |_| Some(line.clone()))))
}

fn merge(source: &JsonRecord, current: &JsonRecord) -> JsonRecord {
    let mut next = current.clone();
    next.extend(source.clone());
    next
}

fn derived(name: &str, change: impl FnOnce(&mut DeriveJson)) -> SharedEntry {
    let mut derived = DeriveJson::new(|source, current, _| merge(source, current));
    change(&mut derived);
    entry(name, SharedHow::DeriveJson(Box::new(derived)))
}

fn codes(report: &AccountFolderReport) -> Vec<AccountFolderProblemCode> {
    report.problems.iter().map(|problem| problem.code).collect()
}

/// The one problem: its entry, what stood there and where that led.
fn user_owned(report: &AccountFolderReport) -> (&str, UserOwnedShape, Option<LinkTargetClass>) {
    let [problem] = report.problems.as_slice() else {
        unreachable!("not one problem: {report:?}");
    };
    assert_eq!(problem.code, AccountFolderProblemCode::UserOwned);
    (&problem.entry, problem.shape.unwrap(), problem.link_target)
}

const CLEAN: AccountFolderReport = AccountFolderReport {
    problems: Vec::new(),
    conversation_link_failed: false,
    history_private: false,
};

#[tokio::test]
async fn shares_conversations_and_history_with_the_home() {
    let bench = bench();
    bench.write("home/projects/C--repo/session-1.jsonl", "one");
    bench.write("home/history.jsonl", "first\n");
    bench.write("home/state.json", r#"{"done":true,"login":"one"}"#);
    let before = bench.snapshot("home");
    let entries = [
        projects(),
        linked("file-history", true),
        linked("skills", false),
        history(),
        derived("state.json", |_| {}),
    ];
    assert_eq!(bench.provision(&entries).await, CLEAN);
    // A session of the account writes into the home. A folder the home lacked is made there.
    bench.write(
        &format!("{ACCOUNT}/projects/C--repo/session-2.jsonl"),
        "two",
    );
    bench.write(
        &format!("{ACCOUNT}/skills/review.md"),
        "made from the account",
    );
    assert_eq!(bench.read("home/projects/C--repo/session-2.jsonl"), "two");
    assert_eq!(bench.read("home/skills/review.md"), "made from the account");
    let history = format!("{ACCOUNT}/history.jsonl");
    SystemFiles
        .append_private(&bench.path(&history), b"second\n")
        .unwrap();
    assert_eq!(bench.read("home/history.jsonl"), "first\nsecond\n");
    assert_eq!(bench.provision(&entries).await, CLEAN);
    // Without the account's folder nothing of the home is gone.
    bench.remove(ACCOUNT);
    let after = bench.snapshot("home");
    for (path, text) in before {
        assert!(after[&path].starts_with(&text), "{path}");
    }
    assert!(after.contains_key("home/projects/C--repo/session-2.jsonl"));
}

#[tokio::test]
async fn moves_what_the_account_had_into_the_home_and_keeps_a_clash_aside() {
    let bench = bench();
    bench.write("home/projects/repo/session-1.jsonl", "of the home");
    bench.write("home/projects/file", "a file in the home");
    bench.write("home/history.jsonl", "shared\nfirst");
    for (name, text) in [
        ("projects/repo/session-1.jsonl", "clashing copy"),
        ("projects/repo/session-9.jsonl", "account own"),
        ("projects/file/session.jsonl", "in a folder"),
        ("agents/reviewer.md", "made before the link"),
        ("history.jsonl", "shared\n\nfrom account\n"),
    ] {
        bench.write(&format!("{ACCOUNT}/{name}"), text);
    }
    let report = bench
        .provision(&[projects(), linked("agents", false), history()])
        .await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::KeptAside]);
    assert_eq!(report.problems[0].entry, "projects");
    assert!(!report.conversation_link_failed);
    assert_eq!(
        bench.read("home/projects/repo/session-1.jsonl"),
        "of the home"
    );
    assert_eq!(
        bench.read("home/projects/repo/session-9.jsonl"),
        "account own"
    );
    assert_eq!(bench.read("home/projects/file"), "a file in the home");
    assert_eq!(
        bench.read("home/agents/reviewer.md"),
        "made before the link"
    );
    assert!(bench.leads_to(&format!("{ACCOUNT}/agents"), "home/agents"));
    let aside = format!("{ACCOUNT}/{}", bench.aside("projects").unwrap());
    assert_eq!(
        aside,
        format!("{ACCOUNT}/projects.kangentic-kept-1767323045678")
    );
    let clash = bench.read(&format!("{aside}/repo/session-1.jsonl"));
    assert_eq!(clash, "clashing copy");
    assert_eq!(
        bench.read(&format!("{aside}/file/session.jsonl")),
        "in a folder"
    );
    assert_eq!(
        bench.read("home/history.jsonl"),
        "shared\nfirst\nfrom account\n"
    );
}

#[tokio::test]
async fn a_conversation_that_cannot_move_into_the_home_is_kept_aside() {
    let bench = bench();
    bench.write("home/projects/repo/session-1.jsonl", "of the home");
    let held = format!("{ACCOUNT}/projects/repo/session-2.jsonl");
    bench.write(&held, "held open");
    bench.disk.refuse("rename from", &bench.path(&held));
    let report = bench.provision(&[projects()]).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::KeptAside]);
    let aside = format!("{ACCOUNT}/{}", bench.aside("projects").unwrap());
    assert_eq!(
        bench.read(&format!("{aside}/repo/session-2.jsonl")),
        "held open"
    );
    assert!(!bench.exists("home/projects/repo/session-2.jsonl"));
    assert!(bench.leads_to(&format!("{ACCOUNT}/projects"), "home/projects"));
}

/// The name of a kept copy has the time in milliseconds, and the clock stands still here.
#[tokio::test]
async fn a_second_clash_in_the_same_moment_leaves_the_first_copy() {
    let bench = bench();
    let (link, clash) = (
        format!("{ACCOUNT}/projects"),
        format!("{ACCOUNT}/projects/session-1.jsonl"),
    );
    bench.write("home/projects/session-1.jsonl", "of the home");
    bench.write(&clash, "first copy");
    let report = bench.provision(&[projects()]).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::KeptAside]);
    bench.remove(&link);
    bench.write(&clash, "second copy");
    let report = bench.provision(&[projects()]).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::LinkFailed]);
    assert!(report.problems[0].detail.starts_with("Could not clear "));
    let aside = format!("{ACCOUNT}/{}", bench.aside("projects").unwrap());
    assert_eq!(
        bench.read(&format!("{aside}/session-1.jsonl")),
        "first copy"
    );
    assert_eq!(bench.read(&clash), "second copy");
    assert_eq!(bench.read("home/projects/session-1.jsonl"), "of the home");
}

/// A symbolic link needs a right that most users of Windows do not have. A junction needs none.
#[cfg(windows)]
#[tokio::test]
async fn links_a_folder_through_a_junction() {
    let bench = bench();
    assert_eq!(bench.provision(&[projects()]).await, CLEAN);
    let link = bench.path(&format!("{ACCOUNT}/projects"));
    assert!(junction::exists(link).unwrap());
}

/// A folder that could not become a junction would look like the account's own, and hide what the home has.
#[cfg(windows)]
#[test]
fn leaves_no_folder_behind_when_a_junction_cannot_be_made() {
    let temporary = tempfile::tempdir().unwrap();
    let link = temporary
        .path()
        .join("projects")
        .to_string_lossy()
        .into_owned();
    // Longer than a junction can hold.
    let target = format!(r"C:\{}", "a".repeat(10_000));
    assert!(SystemFiles.link_directory(&target, &link).is_err());
    assert!(!SystemFiles.exists(&link));
    // A folder that was there before stays.
    SystemFiles.create_new_directory(&link).unwrap();
    assert!(SystemFiles.link_directory(&target, &link).is_err());
    assert!(SystemFiles.exists(&link));
}

#[tokio::test]
async fn drops_an_inherited_home_that_leads_to_an_account_through_a_link() {
    let bench = bench();
    bench.make_folder(ACCOUNT);
    bench.link(ACCOUNT, "work/of-an-account");
    bench.link("home", "work/of-the-user");
    let name = "CLAUDE_CONFIG_DIR".to_owned();
    let sources = [HomeVariables {
        agent: "claude".to_owned(),
        variables: vec![name.clone()],
    }];
    for (link, is_dropped) in [("work/of-an-account", true), ("work/of-the-user", false)] {
        let mut environment = Environment::from_iter([(name.clone(), bench.path(link))]);
        let dropped = InheritedHomes::default().drop_account_homes(
            &SystemFiles,
            Platform::current(),
            &mut environment,
            &bench.path("accounts"),
            &sources,
        );
        assert_eq!(!dropped.is_empty(), is_dropped, "{link}");
        assert_eq!(environment.is_empty(), is_dropped, "{link}");
    }
}

#[tokio::test]
async fn marks_a_history_that_cannot_be_shared() {
    let bench = bench();
    bench.disk.refuse("same disk", &bench.path(ACCOUNT));
    let other = SharedHow::HardlinkFile {
        holds: HardlinkHolds::Other,
    };
    let report = bench.provision(&[entry("other", other)]).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::HistoryPrivate]);
    assert!(!report.history_private);
    let report = bench.provision(&[history()]).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::HistoryPrivate]);
    assert!(report.history_private && !report.conversation_link_failed);
    assert!(!bench.exists(&format!("{ACCOUNT}/history.jsonl")));
}

#[tokio::test]
async fn blocks_the_account_when_something_else_stands_where_conversations_go() {
    let bench = bench();
    let link = format!("{ACCOUNT}/projects");
    bench.link("elsewhere", &link);
    // Later runs under another home find no recorded home that names it.
    for home in ["home", "inherited"] {
        let report = bench
            .provision_with(home, &[projects()], bench.known(Some("inherited")))
            .await;
        assert!(report.conversation_link_failed);
        let other = Some(LinkTargetClass::Other);
        assert_eq!(
            user_owned(&report),
            ("projects", UserOwnedShape::LinkElsewhere, other)
        );
        assert_eq!(bench.recorded_home(), Value::Null);
    }
    bench.write(&format!("{ACCOUNT}/skills"), "not a folder");
    let report = bench.provision(&[linked("skills", false)]).await;
    assert_eq!(user_owned(&report), ("skills", UserOwnedShape::File, None));
    assert!(!report.conversation_link_failed);
    assert_eq!(bench.recorded_home(), json!(bench.path("home")));
    // A link of the user's stays there too, and blocks nothing.
    let agents = format!("{ACCOUNT}/agents");
    bench.link("elsewhere", &agents);
    let report = bench.provision(&[linked("agents", false)]).await;
    let other = Some(LinkTargetClass::Other);
    assert_eq!(
        user_owned(&report),
        ("agents", UserOwnedShape::LinkElsewhere, other)
    );
    assert!(!report.conversation_link_failed);
    assert!(bench.leads_to(&agents, "elsewhere"));
}

#[tokio::test]
async fn follows_the_default_home_without_touching_the_one_before() {
    let bench = bench();
    let (link, plan_link) = (format!("{ACCOUNT}/projects"), format!("{ACCOUNT}/plans"));
    bench.write("home/projects/session-1.jsonl", "one");
    bench.write("home/plans/calm-river.md", "# Plan");
    bench.link("home/projects", &link);
    bench.link("home/plans", &plan_link);
    let entries = [projects(), plans()];
    // Links to the built-in home, one of which reads back with a long-path prefix.
    if cfg!(windows) {
        *lock(&bench.disk.link_prefix) = r"\\?\";
    }
    let report = bench
        .provision_with("inherited", &entries, bench.known(Some("home")))
        .await;
    assert_eq!(report, CLEAN);
    assert!(bench.leads_to(&link, "inherited/projects"));
    assert_eq!(bench.kind(&plan_link), EntryKind::Directory);
    assert!(bench.names_in(&plan_link).is_empty());
    *lock(&bench.disk.link_prefix) = "";
    // The recorded home is enough from here on.
    for home in ["home", "inherited", "home"] {
        let report = bench
            .provision_with(home, &entries, KnownHomes::default())
            .await;
        assert_eq!(report, CLEAN);
        assert!(bench.leads_to(&link, &format!("{home}/projects")));
        assert_eq!(bench.recorded_home(), json!(bench.path(home)));
    }
    bench.remove(&plan_link);
    bench.link("home/plans", &plan_link);
    let report = bench
        .provision_with("inherited", &entries, KnownHomes::default())
        .await;
    assert_eq!(report, CLEAN);
    assert_eq!(bench.kind(&plan_link), EntryKind::Directory);
    assert_eq!(bench.read("home/projects/session-1.jsonl"), "one");
    assert_eq!(bench.read("home/plans/calm-river.md"), "# Plan");
}

#[tokio::test]
async fn takes_only_a_link_of_the_app_for_its_own() {
    let link = format!("{ACCOUNT}/projects");
    let (account, builtin) = (
        LinkTargetClass::KangenticAccount,
        LinkTargetClass::BuiltinHome,
    );
    for (target, expected) in [
        ("accounts/claude/3/projects", None),
        ("accounts/claude/3/notes", Some(account)),
        ("accounts/claude/3/deeper/projects", Some(account)),
        ("builtin/projects", None),
        ("builtin/notes", Some(builtin)),
    ] {
        let bench = bench();
        bench.link(target, &link);
        bench.write(&format!("{target}/kept.jsonl"), "kept");
        let report = bench
            .provision_with("home", &[projects()], bench.known(Some("builtin")))
            .await;
        if let Some(expected) = expected {
            assert!(bench.leads_to(&link, target), "{target}");
            assert!(report.conversation_link_failed);
            let shape = UserOwnedShape::LinkElsewhere;
            assert_eq!(user_owned(&report), ("projects", shape, Some(expected)));
        } else {
            assert_eq!(report, CLEAN, "{target}");
            assert!(bench.leads_to(&link, "home/projects"));
        }
        assert_eq!(bench.read(&format!("{target}/kept.jsonl")), "kept");
    }
}

#[tokio::test]
async fn replaces_a_link_that_leads_nowhere() {
    let bench = bench();
    let (link, plan_link) = (format!("{ACCOUNT}/projects"), format!("{ACCOUNT}/plans"));
    bench.link("gone", &link);
    bench.link("home/plans", &plan_link);
    bench.remove("gone");
    bench.remove("home/plans");
    assert_eq!(bench.provision(&[projects(), plans()]).await, CLEAN);
    assert!(bench.leads_to(&link, "home/projects"));
    assert_eq!(bench.kind(&plan_link), EntryKind::Directory);
    // A folder of the account's own stays, unless its link names some other place, such as a drive that is away.
    bench.write(&format!("{plan_link}/own.md"), "kept");
    assert_eq!(bench.provision(&[plans()]).await, CLEAN);
    assert_eq!(bench.read(&format!("{plan_link}/own.md")), "kept");
    assert!(!bench.exists("home/plans"));
    bench.remove(&plan_link);
    for is_there in [true, false] {
        if is_there {
            bench.link("elsewhere", &plan_link);
        } else {
            bench.remove("elsewhere");
        }
        let report = bench.provision(&[plans()]).await;
        let shape = UserOwnedShape::LinkElsewhere;
        assert_eq!(
            user_owned(&report),
            ("plans", shape, Some(LinkTargetClass::Other))
        );
        assert!(!report.conversation_link_failed);
        assert_eq!(bench.kind(&plan_link), EntryKind::Link);
    }
}

#[tokio::test]
async fn reports_what_the_disk_refuses() {
    let bench = bench();
    let failed = [AccountFolderProblemCode::LinkFailed];
    let (link, plan_link) = (format!("{ACCOUNT}/projects"), format!("{ACCOUNT}/plans"));
    // A folder that cannot be made in the home.
    bench.disk.refuse("mkdir", &bench.path("home/agents"));
    let report = bench.provision(&[linked("agents", false)]).await;
    assert_eq!(codes(&report), failed);
    assert!(!report.conversation_link_failed && !bench.exists(&format!("{ACCOUNT}/agents")));
    // Links that are held.
    bench.link("home/projects", &link);
    bench.link("home/plans", &plan_link);
    bench.disk.refuse("remove", &bench.path(&link));
    bench.disk.refuse("remove", &bench.path(&plan_link));
    let known = bench.known(Some("home"));
    let report = bench
        .provision_with("inherited", &[plans()], known.clone())
        .await;
    assert_eq!(codes(&report), failed);
    assert!(report.problems[0].detail.contains("resource busy"));
    assert!(!report.conversation_link_failed);
    let report = bench
        .provision_with("inherited", &[projects()], known)
        .await;
    assert_eq!(codes(&report), failed);
    assert!(report.conversation_link_failed);
    assert!(bench.leads_to(&link, "home/projects") && bench.leads_to(&plan_link, "home/plans"));
    // The home itself.
    bench.disk.refuse("mkdir", &bench.path("home"));
    let report = bench.provision(&[]).await;
    assert_eq!(
        (codes(&report).as_slice(), report.problems[0].entry.as_str()),
        (&failed[..], ".")
    );
    assert!(report.conversation_link_failed);
}

#[tokio::test]
async fn reports_a_link_the_disk_does_not_make() {
    let bench = bench();
    let links = ["projects", "skills", "history.jsonl"].map(|name| format!("{ACCOUNT}/{name}"));
    for link in &links {
        bench.disk.refuse("link", &bench.path(link));
    }
    for (entry, blocks) in [(projects(), true), (linked("skills", false), false)] {
        let report = bench.provision(&[entry]).await;
        assert_eq!(codes(&report), [AccountFolderProblemCode::LinkFailed]);
        assert!(report.problems[0].detail.starts_with("Could not link "));
        assert_eq!(report.conversation_link_failed, blocks);
    }
    bench.write(&links[2], "of the account\n");
    let report = bench.provision(&[history()]).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::HistoryPrivate]);
    assert!(report.history_private && !report.conversation_link_failed);
    // Its lines are in the home by then.
    assert_eq!(bench.read("home/history.jsonl"), "of the account\n");
    assert!(links.iter().all(|link| !bench.exists(link)));
    bench.disk.refuse_nothing();
    let entries = [projects(), linked("skills", false), history()];
    assert_eq!(bench.provision(&entries).await, CLEAN);
    assert!(bench.leads_to(&links[0], "home/projects"));
    assert_eq!(bench.read(&links[2]), "of the account\n");
}

/// What another program does between the look at a link and its removal is left as it is.
#[tokio::test]
async fn leaves_a_link_that_changed_while_it_was_about_to_be_replaced() {
    for change in [Change::Gone, Change::Held] {
        let bench = bench();
        let (link, plan_link) = (format!("{ACCOUNT}/projects"), format!("{ACCOUNT}/plans"));
        bench.link("accounts/claude/3/projects", &link);
        bench.link("home/plans", &plan_link);
        for held in [&link, &plan_link] {
            bench.disk.change_after(1, &bench.path(held), change);
        }
        let report = bench
            .provision_with("home", &[projects(), plans()], bench.known(None))
            .await;
        match change {
            Change::Gone => {
                assert_eq!(report, CLEAN);
                assert!(!bench.exists(&link) && !bench.exists(&plan_link));
            }
            Change::Held => {
                assert_eq!(codes(&report), [AccountFolderProblemCode::LinkFailed; 2]);
                for problem in &report.problems {
                    let detail = &problem.detail;
                    assert!(detail.starts_with("Could not remove the link "), "{detail}");
                }
                assert!(report.conversation_link_failed);
                bench.disk.changes.lock().unwrap().clear();
                assert!(bench.leads_to(&link, "accounts/claude/3/projects"));
                assert!(bench.leads_to(&plan_link, "home/plans"));
            }
        }
    }
}

#[tokio::test]
async fn reports_a_folder_of_its_own_that_cannot_be_made() {
    let bench = bench();
    let folder = format!("{ACCOUNT}/plans");
    bench.disk.refuse("mkdir", &bench.path(&folder));
    let report = bench.provision(&[plans()]).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::LinkFailed]);
    assert!(report.problems[0].detail.starts_with("Could not create "));
    assert!(!report.conversation_link_failed);
    assert!(!bench.exists(&folder));
}

/// A conversation that its CLI removes while the folder moves into the home is no clash, and nothing is kept aside.
#[tokio::test]
async fn passes_over_a_file_that_went_away_while_the_folder_was_cleared() {
    let bench = bench();
    let held = format!("{ACCOUNT}/projects/session-1.jsonl");
    bench.write(&held, "one");
    bench.disk.change_after(0, &bench.path(&held), Change::Gone);
    assert_eq!(bench.provision(&[projects()]).await, CLEAN);
    assert!(bench.leads_to(&format!("{ACCOUNT}/projects"), "home/projects"));
    assert_eq!(bench.aside("projects"), None);
}

#[tokio::test]
async fn adds_nothing_to_the_history_of_the_home_that_has_every_line() {
    let bench = bench();
    bench.write("home/history.jsonl", "first\nsecond\n");
    bench.write(&format!("{ACCOUNT}/history.jsonl"), "second\n\nfirst\n");
    assert_eq!(bench.provision(&[history()]).await, CLEAN);
    assert_eq!(bench.read("home/history.jsonl"), "first\nsecond\n");
    assert_eq!(
        bench.read(&format!("{ACCOUNT}/history.jsonl")),
        "first\nsecond\n"
    );
}

#[tokio::test]
async fn links_the_folder_inside_the_account_that_holds_its_data() {
    let bench = bench();
    let link = format!("{ACCOUNT}/data/projects");
    let provision = async |home: &str| {
        let known_homes = bench.known(Some("home"));
        let input = ProvisionInput {
            account_data_subfolder: Some("data".to_owned()),
            ..bench.input(home, &[projects()], known_homes)
        };
        bench.folders.provision(input).await.unwrap()
    };
    // The same entry of another account counts as a link of the app.
    bench.link("accounts/claude/3/data/projects", &link);
    assert_eq!(provision("home").await, CLEAN);
    assert!(bench.leads_to(&link, "home/projects"));
    assert!(!bench.exists(&format!("{ACCOUNT}/projects")));
    assert_eq!(bench.recorded_home(), json!(bench.path("home")));
    assert_eq!(provision("inherited").await, CLEAN);
    assert!(bench.leads_to(&link, "inherited/projects"));
}

#[tokio::test]
async fn never_writes_a_file_through_a_link_or_over_a_folder() {
    let bench = bench();
    for name in ["settings.json", "NOTES.md", "state.json"] {
        bench.write(&format!("home/{name}"), "{}");
        bench.link("elsewhere", &format!("{ACCOUNT}/{name}"));
    }
    for required in [false, true] {
        let report = bench
            .provision(&[copied("settings.json", required, false)])
            .await;
        assert_eq!(
            user_owned(&report),
            ("settings.json", UserOwnedShape::Link, None)
        );
        assert_eq!(report.conversation_link_failed, required);
    }
    let report = bench.provision(&[imported("NOTES.md")]).await;
    assert_eq!(
        user_owned(&report),
        ("NOTES.md", UserOwnedShape::NotAFile, None)
    );
    let kept = derived("state.json", |derived| {
        derived.keep_account_parts = true;
        derived.user_parts = Some(Arc::new(JsonRecord::clone));
    });
    let report = bench.provision(&[kept]).await;
    assert_eq!(
        user_owned(&report),
        ("state.json", UserOwnedShape::Link, None)
    );
    assert!(bench.names_in("elsewhere").is_empty());

    bench.write("home/folder.json", "{}");
    bench.make_folder(&format!("{ACCOUNT}/folder.json"));
    let report = bench.provision(&[imported("folder.json")]).await;
    assert_eq!(
        user_owned(&report),
        ("folder.json", UserOwnedShape::NotAFile, None)
    );
    assert_eq!(
        bench
            .provision(&[copied("folder.json", false, false)])
            .await,
        CLEAN
    );
    let report = bench.provision(&[copied("folder.json", true, false)]).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::LinkFailed]);
    assert!(report.conversation_link_failed);
    let left = bench.names_in(ACCOUNT);
    assert!(!left.iter().any(|name| name.contains(".tmp.")), "{left:?}");
}

#[tokio::test]
async fn keeps_a_text_it_cannot_move_aside() {
    let bench = bench();
    let notes = format!("{ACCOUNT}/NOTES.md");
    bench.write("home/NOTES.md", "of the home");
    bench.write("home/settings.json", "{}");
    bench.write(&notes, "of the account");
    let entries = [imported("NOTES.md"), copied("settings.json", false, false)];
    for call in ["lstat", "rename from"] {
        bench.disk.refuse(call, &bench.path(&notes));
        let report = bench.provision(&entries).await;
        assert_eq!(codes(&report), [AccountFolderProblemCode::LinkFailed]);
        assert_eq!(bench.read(&notes), "of the account");
        // The entries after it still run.
        assert_eq!(bench.read(&format!("{ACCOUNT}/settings.json")), "{}");
        bench.disk.refuse_nothing();
    }
    let report = bench.provision(&entries).await;
    assert_eq!(codes(&report), [AccountFolderProblemCode::KeptAside]);
    assert_eq!(bench.read(&notes), "@home/NOTES.md\n");
    let aside = bench.aside("NOTES.md").unwrap();
    assert_eq!(bench.read(&format!("{ACCOUNT}/{aside}")), "of the account");
}

#[tokio::test]
async fn records_nothing_for_a_write_that_does_not_land() {
    let bench = bench();
    let replaced = [AccountFolderProblemCode::ChangeReplaced];
    let (settings, state) = (
        format!("{ACCOUNT}/settings.json"),
        format!("{ACCOUNT}/state.json"),
    );
    let whole = derived("state.json", |derived| {
        derived.user_parts = Some(Arc::new(JsonRecord::clone));
    });
    let entries = [copied("settings.json", false, true), whole];
    bench.write("home/settings.json", r#"{"theme":"dark"}"#);
    bench.write("home/state.json", r#"{"theme":"dark"}"#);
    assert_eq!(bench.provision(&entries).await, CLEAN);
    bench.write(&settings, r#"{"theme":"light"}"#);
    bench.write(&state, r#"{"theme":"light"}"#);
    bench.disk.refuse("rename", &bench.path(&settings));
    *lock(&bench.writer.refused) = Some(bench.path(&state));
    assert_eq!(bench.provision(&entries).await, CLEAN);
    assert_eq!(bench.read(&settings), r#"{"theme":"light"}"#);
    assert_eq!(bench.read(&state), r#"{"theme":"light"}"#);
    bench.disk.refuse_nothing();
    *lock(&bench.writer.refused) = None;
    let report = bench.provision(&entries).await;
    assert_eq!(codes(&report), [replaced, replaced].concat());
    // The record holds hashes only, and is never in the home.
    let record = bench.read(&format!("{ACCOUNT}/{HOME_RECORD_FILE}"));
    assert!(!record.contains("dark"));
    assert_eq!(bench.names_in("home").len(), 2);
}

#[tokio::test]
async fn writes_each_file_under_a_source_of_its_own() {
    let bench = bench();
    bench.write("home/state.json", r#"{"a":1}"#);
    bench.write("home/settings.json", r#"{"a":1}"#);
    let named = derived("settings.json", |derived| {
        derived.write_source = Some("agent_account_settings".to_owned());
        derived.user_parts = Some(Arc::new(JsonRecord::clone));
    });
    assert_eq!(
        bench
            .provision(&[derived("state.json", |_| {}), named])
            .await,
        CLEAN
    );
    let sources = lock(&bench.writer.sources).clone();
    let expected = [
        ("state.json", "agent_account_state"),
        ("settings.json", "agent_account_settings"),
        (HOME_RECORD_FILE, "agent_account_home_record"),
    ];
    assert_eq!(
        sources,
        expected.map(|(name, source)| (name.to_owned(), source.to_owned()))
    );
}

#[tokio::test]
async fn skips_a_folder_only_another_system_has() {
    let bench = bench();
    for (name, platform) in [
        ("windows", Platform::Windows),
        ("macos", Platform::MacOs),
        ("linux", Platform::Linux),
    ] {
        let is_linked = platform == Platform::current();
        let how = SharedHow::LinkDir {
            conversation_bearing: true,
            only_on: Some(vec![platform]),
        };
        assert_eq!(bench.provision(&[entry(name, how)]).await, CLEAN);
        assert_eq!(bench.exists(&format!("home/{name}")), is_linked);
        assert_eq!(bench.exists(&format!("{ACCOUNT}/{name}")), is_linked);
    }
}

/// A state file whose lock waits until the gate opens. `entered` hears that it does.
fn gated(entered: &Arc<Notify>, gate: &Arc<Semaphore>) -> SharedEntry {
    let (entered, gate) = (entered.clone(), gate.clone());
    derived("state.json", |derived| {
        derived.lock = Some(Arc::new(move |_, work| {
            let (entered, gate) = (entered.clone(), gate.clone());
            Box::pin(async move {
                entered.notify_one();
                gate.acquire().await?.forget();
                work.await
            })
        }));
    })
}

#[tokio::test]
async fn refreshes_one_folder_at_a_time_and_two_side_by_side() {
    let bench = bench();
    let (entered, gate) = (Arc::new(Notify::new()), Arc::new(Semaphore::new(0)));
    let settings = copied("settings.json", false, true);
    let entries = [settings.clone(), gated(&entered, &gate)];
    bench.write("home/settings.json", "dark");
    let first = bench
        .folders
        .provision(bench.input("home", &entries, KnownHomes::default()));
    entered.notified().await;
    bench.write("home/settings.json", "blue");
    let second = bench
        .folders
        .provision(bench.input("home", &entries, KnownHomes::default()));
    // Another account's refresh ends while this one waits for its lock.
    let mut other = bench.input("home", &[settings], KnownHomes::default());
    other.account_folder = bench.path("accounts/claude/3");
    assert_eq!(bench.folders.provision(other).await.unwrap(), CLEAN);
    assert_eq!(bench.read("accounts/claude/3/settings.json"), "blue");
    assert_eq!(bench.read(&format!("{ACCOUNT}/settings.json")), "dark");
    gate.add_permits(2);
    // The second judges by the record the first left, so it finds no change of the account's.
    assert_eq!(first.await.unwrap(), CLEAN);
    assert_eq!(second.await.unwrap(), CLEAN);
    assert_eq!(bench.read(&format!("{ACCOUNT}/settings.json")), "blue");
}

#[tokio::test]
async fn goes_on_after_a_refresh_that_failed_and_runs_one_nobody_waits_for() {
    let bench = bench();
    bench.write("home/state.json", r#"{"a":1}"#);
    let gate = Arc::new(Semaphore::new(0));
    gate.close();
    let failing = gated(&Arc::new(Notify::new()), &gate);
    let input = bench.input("home", &[failing], KnownHomes::default());
    let failed = bench.folders.provision(input).await;
    assert!(matches!(failed, Err(FolderError::Entry(_))), "{failed:?}");
    let entries = [derived("state.json", |_| {})];
    drop(
        bench
            .folders
            .provision(bench.input("home", &entries, KnownHomes::default())),
    );
    assert_eq!(bench.provision(&[]).await, CLEAN);
    assert_eq!(
        bench.read_json(&format!("{ACCOUNT}/state.json")),
        json!({ "a": 1 })
    );
}

/// A read of every file is under way until it is let go.
struct Reading {
    done: Arc<Semaphore>,
    asked: Notify,
}

impl OpenReads for Reading {
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        NothingRead.read_tracked(path)
    }

    fn is_rename_blocked(&self, _path: &Path) -> bool {
        true
    }

    fn blocking_rename(&self, _path: &Path) -> Option<Later<()>> {
        self.asked.notify_one();
        let done = Arc::clone(&self.done);
        Some(Box::pin(async move {
            done.acquire().await.unwrap().forget();
        }))
    }
}

#[tokio::test]
async fn writes_a_derived_file_once_the_reads_of_it_are_done_inside_its_lock() {
    let reading = Arc::new(Reading {
        done: Arc::new(Semaphore::new(0)),
        asked: Notify::new(),
    });
    let bench = bench_with(reading.clone(), Environment::new());
    bench.write("home/state.json", r#"{"theme":"dark"}"#);
    let (entered, gate) = (Arc::new(Notify::new()), Arc::new(Semaphore::new(1)));
    let entries = [gated(&entered, &gate)];
    let refreshed = bench
        .folders
        .provision(bench.input("home", &entries, KnownHomes::default()));
    entered.notified().await;
    reading.asked.notified().await;
    assert!(!bench.exists(&format!("{ACCOUNT}/state.json")));
    reading.done.add_permits(1);
    assert_eq!(refreshed.await.unwrap(), CLEAN);
    assert_eq!(
        bench.read_json(&format!("{ACCOUNT}/state.json")),
        json!({ "theme": "dark" })
    );
}

#[tokio::test]
async fn refuses_a_folder_of_the_user_that_overlaps_the_home() {
    let bench = bench();
    let platform = Platform::current();
    bench.make_folder("home/inner");
    bench.make_folder("claude-work");
    // A link of the user that leads elsewhere refuses nothing.
    bench.link("elsewhere", "claude-work/notes");
    bench.link("home/projects", "linking/projects");
    bench.write("a-file", "");
    let home = bench.path("home");
    let check =
        |folder: &str| check_existing_folder(&SystemFiles, platform, folder, &home).unwrap();
    assert_eq!(check(&home), Some(ExistingFolderRefusal::IsDefaultHome));
    for (inside, expected) in [
        ("home/inner", Some(ExistingFolderRefusal::InsideDefaultHome)),
        ("linking", Some(ExistingFolderRefusal::LinksIntoDefaultHome)),
        ("claude-work", None),
        ("nope", Some(ExistingFolderRefusal::Missing)),
        ("a-file", Some(ExistingFolderRefusal::Missing)),
    ] {
        assert_eq!(check(&bench.path(inside)), expected, "{inside}");
    }
    assert_eq!(
        check(&bench.root),
        Some(ExistingFolderRefusal::ContainsDefaultHome)
    );
    // A link counts as the place it leads to.
    let (link, target) = (
        bench.path("linking/projects/x/.."),
        bench.path("home/projects"),
    );
    assert!(is_inside_or_same(&SystemFiles, platform, &link, &target));
}

#[tokio::test]
async fn keeps_a_test_run_away_from_the_home_of_the_user() {
    for (name, value, refuses) in [
        ("NODE_ENV", "test", true),
        ("NODE_ENV", "production", false),
        ("VITEST", "true", true),
        ("VITEST", "", false),
    ] {
        let environment = Environment::from_iter([(name.to_owned(), value.to_owned())]);
        let bench = bench_with(Arc::new(NothingRead), environment);
        let host = bench.folders.host();
        let refused = host.refuse_real_home_under_test(&bench.path("user/.claude"));
        assert_eq!(
            matches!(refused, Err(FolderError::RealHomeUnderTest(_))),
            refuses,
            "{name}={value}"
        );
        host.refuse_real_home_under_test(&bench.path("tmp/home"))
            .unwrap();
        host.refuse_real_home_under_test(&bench.path("other"))
            .unwrap();
    }
}
