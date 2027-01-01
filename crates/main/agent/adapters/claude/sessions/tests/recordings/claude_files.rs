//! What is written to Claude's own files, and what they prove.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_claude::claude::launch::claude_json_lock::ClaudeJsonLock;
use kangentic_agent_claude::claude::transcript::transcript_parser::claude_project_slug;
use kangentic_agent_claude_sessions::claude::conversation_gone::*;
use kangentic_agent_claude_sessions::claude::project_relocation::migrate_claude_project_data;
use kangentic_agent_claude_sessions::claude::remote_trust::*;
use kangentic_agent_claude_sessions::claude::resume_transcript::describe_claude_resume_transcript;
use kangentic_agent_claude_sessions::claude::trust_manager::*;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, SshCliPlace, SshRoot};
use kangentic_agent_common::agent::host_files::*;
use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_agent_common::process::NodeError;
use kangentic_port_fixtures::Case;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::bench::{distro_target, variables};
use crate::claude_bench::ClaudeBench;
use crate::computer::Computer;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::load;

const STATE: &str = "/home/dev/.claude.json";
const WORKTREE: &str = "/p/repo/.kangentic/worktrees/fix";

fn place_of(kind: Option<&str>) -> Option<CliPlace> {
    kind.map(|_| distro_target("/usr/bin/claude").place().clone())
}

/// The computer of a recording, whose Claude has its home there.
fn computer(disk: FakeDisk, platform: Platform, config_directory: Option<&str>) -> Computer {
    let environment = match config_directory {
        Some(directory) => variables([("CLAUDE_CONFIG_DIR", directory)]),
        None => variables([]),
    };
    Computer::new(disk, platform, environment)
}

/// Writes to the fake disk and keeps the mode.
struct PrivateFiles {
    disk: Arc<FakeDisk>,
    modes: Mutex<Vec<u32>>,
    /// Whether the file itself is cut short by the time its copy is there, as by a disk that is full.
    cuts_short: AtomicBool,
    /// Whether the file itself cannot be read any more by then.
    locks_out: AtomicBool,
}

impl WriteWithMode for PrivateFiles {
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        self.modes.lock().unwrap().push(mode);
        if self.cuts_short.load(Ordering::Relaxed) {
            self.disk.put(STATE, "{\"oauthAccount\":");
        }
        if self.locks_out.load(Ordering::Relaxed) {
            self.disk.fail("read", STATE, ErrorKind::PermissionDenied);
        }
        self.disk.write(path, contents)
    }
}

fn trust_of(computer: &Computer) -> (ClaudeTrust, Arc<PrivateFiles>) {
    let files = Arc::new(PrivateFiles {
        disk: Arc::clone(&computer.disk),
        modes: Mutex::default(),
        cuts_short: AtomicBool::new(false),
        locks_out: AtomicBool::new(false),
    });
    let machine = computer.machine.clone();
    let lock = ClaudeJsonLock::new(machine.clone());
    (
        ClaudeTrust::new(machine, lock, Arc::clone(&files) as _),
        files,
    )
}

/// `Trust` of `fixtures/record/claude-files.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Trusting {
    call: String,
    #[serde(default)]
    path: String,
    place: Option<String>,
    config_dir: Option<String>,
}

async fn trusts(case: &Case, platform: Platform) {
    let asked: Trusting = case.argument(0);
    let computer = computer(FakeDisk::of(case), platform, asked.config_dir.as_deref());
    let (trust, _) = trust_of(&computer);
    let (path, place) = (asked.path.as_str(), place_of(asked.place.as_deref()));
    let place = place.as_ref();
    match asked.call.as_str() {
        "worktree" => trust.ensure_worktree_trust(path, place).await.unwrap(),
        "server" => trust.ensure_mcp_server_trust(path).await.unwrap(),
        "imports" => trust
            .decline_external_claude_md_imports(path)
            .await
            .unwrap(),
        "spawn" => trust.ensure_spawn_config(path, place).await.unwrap(),
        "remove" => trust.remove_worktree_entry(path, place).await.unwrap(),
        _ => case.assert_returns(&trust.sweep_removed_folder_entries().await.unwrap()),
    }
    case.assert_files(&computer.disk.files());
}

#[tokio::test]
async fn trusts_a_folder() {
    for case in load("claude-trust-linux") {
        trusts(&case, Platform::Linux).await;
    }
    for case in load("claude-trust-windows") {
        trusts(&case, Platform::Windows).await;
    }
}

fn entries(disk: &FakeDisk, path: &str) -> Value {
    serde_json::from_str::<Value>(&disk.files()[path]).unwrap()["projects"].take()
}

/// The cases are those of `trust-manager.test.ts`, from here to the lock that never comes.
#[tokio::test]
async fn trusts_where_links_lead_to() {
    let computer = Computer::linux(FakeDisk::default());
    computer.disk.put(STATE, "{}");
    computer.disk.put_folder("/physical/repo");
    computer.disk.put_link("/linked", "/physical");
    let (trust, _) = trust_of(&computer);
    trust
        .ensure_spawn_config("/linked/repo", None)
        .await
        .unwrap();
    trust
        .ensure_worktree_trust("/linked/repo/new", None)
        .await
        .unwrap();
    let trusted = entries(&computer.disk, STATE);
    let folders: Vec<_> = trusted.as_object().unwrap().keys().collect();
    assert_eq!(folders, ["/physical/repo", "/physical/repo/new"]);
    assert_eq!(
        trusted["/physical/repo"]["enabledMcpjsonServers"],
        json!(["kangentic"])
    );
}

/// What a preview of the port asks for. Each other Claude of the user has the same file open.
#[tokio::test]
async fn a_preview_changes_its_own_folders_only() {
    let computer = Computer::linux(FakeDisk::default());
    let others = json!({
        "/work/project": { "hasTrustDialogAccepted": false, "allowedTools": ["x"] },
        "/work/project/.kangentic/worktrees/gone": { "hasTrustDialogAccepted": true },
        "/data-preview-of-another/clone": { "lastCost": 2 },
    });
    let mut before = json!({ "oauthAccount": { "id": "kept" }, "diffSidebarOpen": true });
    before["projects"] = others.clone();
    computer.disk.put(STATE, before.to_string());
    let (trust, _) = trust_of(&computer);
    trust.change_only_below("/data-preview");

    // Nothing of the preview's own changes, so the file is not written at all.
    trust
        .ensure_worktree_trust("/work/project", None)
        .await
        .unwrap();
    assert_eq!(trust.sweep_removed_folder_entries().await.unwrap(), 0);
    assert_eq!(computer.disk.count("write"), 0);

    trust
        .ensure_spawn_config("/data-preview/clone/.kangentic/worktrees/one", None)
        .await
        .unwrap();
    let mut after: Value = serde_json::from_str(&computer.disk.files()[STATE]).unwrap();
    let own = after["projects"]
        .as_object_mut()
        .unwrap()
        .remove("/data-preview/clone/.kangentic/worktrees/one");
    assert_eq!(own.unwrap()["hasTrustDialogAccepted"], json!(true));
    assert_eq!(after, before);

    trust
        .remove_worktree_entry("/data-preview/clone/.kangentic/worktrees/one", None)
        .await
        .unwrap();
    let after: Value = serde_json::from_str(&computer.disk.files()[STATE]).unwrap();
    assert_eq!(after, before);
}

/// A file without a list of projects gets none for a folder of somebody else.
#[tokio::test]
async fn a_preview_adds_no_empty_list() {
    let computer = Computer::linux(FakeDisk::default());
    computer.disk.put(STATE, "{\"oauthAccount\":{}}");
    let (trust, _) = trust_of(&computer);
    trust.change_only_below("/data-preview");
    trust
        .ensure_worktree_trust("/work/project", None)
        .await
        .unwrap();
    assert_eq!(computer.disk.count("write"), 0);
}

/// Windows has one folder for both spellings.
#[tokio::test]
async fn a_preview_knows_its_folder_in_any_case_on_windows() {
    let disk = FakeDisk::default();
    let state = "C:/Users/dev/.claude.json";
    disk.put(state, "{}");
    let computer = computer(disk, Platform::Windows, None);
    let (trust, _) = trust_of(&computer);
    trust.change_only_below(r"C:\Data-Preview");
    let own = r"c:\data-preview\clone";
    trust.ensure_worktree_trust(own, None).await.unwrap();
    assert_eq!(entries(&computer.disk, state).as_object().unwrap().len(), 1);
}

#[tokio::test]
async fn keeps_the_file_a_link_and_private() {
    let computer = Computer::linux(FakeDisk::default());
    computer.disk.put_folder("/home/dev");
    let (trust, files) = trust_of(&computer);
    trust.ensure_worktree_trust("/p/repo", None).await.unwrap();
    assert_eq!(*files.modes.lock().unwrap(), [0o600]);

    let computer = Computer::linux(FakeDisk::default());
    computer.disk.put_folder("/home/dev");
    computer.disk.put("/dotfiles/claude.json", "{}");
    computer.disk.put_link(STATE, "/dotfiles/claude.json");
    let (trust, _) = trust_of(&computer);
    trust.ensure_worktree_trust("/p/repo", None).await.unwrap();
    assert!(entries(&computer.disk, "/dotfiles/claude.json")["/p/repo"].is_object());
    assert_eq!(computer.disk.files().len(), 1);
}

/// The mode a file had is the one its copy gets, and a link leads to the file whose mode counts.
#[tokio::test]
async fn keeps_the_mode_the_file_had() {
    for (mode, is_link) in [(0o600, false), (0o640, false), (0o600, true)] {
        let computer = Computer::linux(FakeDisk::default());
        computer.disk.put_folder("/home/dev");
        let file = if is_link {
            "/dotfiles/claude.json"
        } else {
            STATE
        };
        computer.disk.put(file, "{}");
        if is_link {
            computer.disk.put_link(STATE, file);
        }
        let as_the_disk_says = 0o100_000 | mode;
        let modes = &computer.disk.modes;
        modes
            .lock()
            .unwrap()
            .insert(file.to_owned(), as_the_disk_says);
        let (trust, files) = trust_of(&computer);
        trust.ensure_worktree_trust("/p/repo", None).await.unwrap();
        assert_eq!(*files.modes.lock().unwrap(), [mode], "{mode:o} {is_link}");
    }
}

/// A computer with a login in the file, and the copy a write makes beside it.
fn with_login() -> (Computer, String) {
    let computer = Computer::linux(FakeDisk::default());
    computer
        .disk
        .put(STATE, r#"{"oauthAccount":{"id":"kept"}}"#);
    (
        computer,
        format!("{STATE}.kangentic-{}.tmp", std::process::id()),
    )
}

fn assert_written(disk: &FakeDisk, path: &str) {
    let data: Value = serde_json::from_str(&disk.files()[path]).unwrap();
    assert_eq!(data["oauthAccount"], json!({ "id": "kept" }));
    assert_eq!(data["diffSidebarOpen"], json!(false));
    assert_eq!(
        data["projects"][WORKTREE]["hasTrustDialogAccepted"],
        json!(true)
    );
}

#[tokio::test]
async fn waits_for_a_file_that_is_held() {
    for (kind, refusals, renames) in [
        (ErrorKind::PermissionDenied, 2, 3),
        (ErrorKind::ResourceBusy, 1, 2),
        // Written in place then.
        (ErrorKind::PermissionDenied, 5, 5),
    ] {
        let (computer, copy) = with_login();
        computer.disk.fail_times("rename", &copy, kind, refusals);
        let (trust, _) = trust_of(&computer);
        trust.ensure_spawn_config(WORKTREE, None).await.unwrap();
        assert_eq!(computer.disk.count("rename"), renames);
        assert_written(&computer.disk, STATE);
        assert_eq!(computer.disk.files().len(), 1);
    }
    let (computer, copy) = with_login();
    computer
        .disk
        .fail("rename", &copy, ErrorKind::CrossesDevices);
    let before = computer.disk.files();
    let (trust, _) = trust_of(&computer);
    let failure = trust.ensure_spawn_config(WORKTREE, None).await.unwrap_err();
    assert!(matches!(failure, ClaudeTrustError::Disk(_)), "{failure}");
    assert_eq!(computer.disk.count("rename"), 1);
    assert_eq!(computer.disk.files(), before);
}

#[tokio::test]
async fn keeps_the_only_whole_copy() {
    let (computer, copy) = with_login();
    computer
        .disk
        .fail("rename", &copy, ErrorKind::PermissionDenied);
    computer.disk.fail("write", STATE, ErrorKind::ResourceBusy);
    let before = computer.disk.files();
    let (trust, files) = trust_of(&computer);
    // Refused before it touched the file.
    let failure = trust.ensure_spawn_config(WORKTREE, None).await.unwrap_err();
    assert_eq!(failure.to_string(), format!("Could not write {STATE}"));
    assert_eq!(computer.disk.files(), before);
    // Refused half way.
    files.cuts_short.store(true, Ordering::Relaxed);
    let failure = trust.ensure_spawn_config(WORKTREE, None).await.unwrap_err();
    let expected = format!("Could not write {STATE}; its complete contents are in {copy}");
    assert_eq!(failure.to_string(), expected);
    assert_written(&computer.disk, &copy);
    assert!(!computer.disk.exists(&format!("{STATE}.lock")));

    // There was no file, so there is nothing to keep.
    let (computer, copy) = with_login();
    computer.disk.remove(STATE);
    computer.disk.put_folder("/home/dev");
    computer
        .disk
        .fail("rename", &copy, ErrorKind::PermissionDenied);
    computer.disk.fail("write", STATE, ErrorKind::ResourceBusy);
    let (trust, _) = trust_of(&computer);
    let failure = trust.ensure_spawn_config(WORKTREE, None).await.unwrap_err();
    assert_eq!(failure.to_string(), format!("Could not write {STATE}"));
    assert_eq!(computer.disk.files(), BTreeMap::new());
}

/// A login that cannot be read is never written over.
#[tokio::test]
async fn leaves_a_file_it_cannot_read() {
    let (computer, copy) = with_login();
    computer
        .disk
        .fail("read", STATE, ErrorKind::PermissionDenied);
    let before = computer.disk.files();
    let (trust, _) = trust_of(&computer);
    trust.ensure_spawn_config(WORKTREE, None).await.unwrap();
    trust.remove_worktree_entry(WORKTREE, None).await.unwrap();
    assert_eq!(trust.sweep_removed_folder_entries().await.unwrap(), 0);
    assert_eq!(computer.disk.files(), before);
    assert_eq!(computer.disk.count("write"), 0);

    // One that cannot be read after a write in place failed may be cut short, so the copy stays.
    let (computer, _) = with_login();
    computer
        .disk
        .fail("rename", &copy, ErrorKind::PermissionDenied);
    computer.disk.fail("write", STATE, ErrorKind::ResourceBusy);
    let (trust, files) = trust_of(&computer);
    files.locks_out.store(true, Ordering::Relaxed);
    let failure = trust.ensure_spawn_config(WORKTREE, None).await.unwrap_err();
    assert!(
        matches!(failure, ClaudeTrustError::CutShort { .. }),
        "{failure}"
    );
    assert_written(&computer.disk, &copy);
}

/// The original's change goes on when nobody waits for it, and gives the lock back at its end.
#[tokio::test(start_paused = true)]
async fn goes_on_when_nobody_waits() {
    let (computer, _) = with_login();
    let old = transcript("/p/old", "c-1");
    computer.disk.put(&old, "one");
    hold_the_lock(&computer);
    let (trust, _) = trust_of(&computer);
    let lock = ClaudeJsonLock::new(computer.machine.clone());
    let wait = Duration::from_millis(500);
    let trusted = tokio::time::timeout(wait, trust.ensure_spawn_config(WORKTREE, None));
    assert!(trusted.await.is_err());
    let moved = migrate_claude_project_data(&computer.machine, &lock, "/p/old", "/p/new");
    assert!(tokio::time::timeout(wait, moved).await.is_err());
    computer.disk.remove_tree(&format!("{STATE}.lock")).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_written(&computer.disk, STATE);
    let files = computer.disk.files();
    assert!(!files.contains_key(&old) && files.contains_key(&transcript("/p/new", "c-1")));
    assert!(!computer.disk.exists(&format!("{STATE}.lock")));
}

#[test]
fn a_shorter_text_takes_the_place_of_a_longer_one() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("claude.json");
    std::fs::write(&path, "a longer text").unwrap();
    let write = |path: &std::path::Path| {
        let path = path.to_str().unwrap();
        SystemFiles.write_with_mode(path, b"{}", 0o600).unwrap();
    };
    write(&path);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
    let new = folder.path().join("new.json");
    write(&new);
    assert_eq!(std::fs::read_to_string(&new).unwrap(), "{}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&new), 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        write(&path);
        assert_eq!(mode(&path), 0o640);
    }
}

#[tokio::test]
async fn removes_left_over_copies_once() {
    let (computer, copy) = with_login();
    let (left, similar) = (
        format!("{STATE}.kangentic-0.tmp"),
        format!("{STATE}.backup"),
    );
    let disk = &computer.disk;
    disk.put(&left, "{}");
    disk.put(&similar, "{}");
    let (trust, files) = trust_of(&computer);
    trust.ensure_spawn_config(WORKTREE, None).await.unwrap();
    assert!(!disk.exists(&left) && disk.exists(&similar));
    disk.put(&left, "{}");
    trust.ensure_spawn_config("/p/second", None).await.unwrap();
    assert!(disk.exists(&left));

    // A write that kept its copy makes the next one look again.
    disk.fail_times("rename", &copy, ErrorKind::PermissionDenied, 5);
    disk.fail_times("write", STATE, ErrorKind::ResourceBusy, 1);
    files.cuts_short.store(true, Ordering::Relaxed);
    trust
        .ensure_spawn_config("/p/third", None)
        .await
        .unwrap_err();
    files.cuts_short.store(false, Ordering::Relaxed);
    assert!(disk.exists(&left) && disk.exists(&copy));
    disk.put(STATE, disk.files()[&copy].clone());
    trust.ensure_spawn_config("/p/fourth", None).await.unwrap();
    assert!(!disk.exists(&left) && !disk.exists(&copy));
    assert_eq!(entries(disk, STATE).as_object().unwrap().len(), 4);
}

#[tokio::test]
async fn loses_no_entry_when_starts_come_together() {
    let (computer, _) = with_login();
    let (trust, _) = trust_of(&computer);
    let folders = ["/p/a", "/p/b", "/p/c", "/p/d"];
    let [a, b, c, d] = folders.map(|folder| trust.ensure_spawn_config(folder, None));
    let (a, b, c, d) = tokio::join!(a, b, c, d);
    for ended in [a, b, c, d] {
        ended.unwrap();
    }
    let trusted = entries(&computer.disk, STATE);
    assert!(
        folders
            .iter()
            .all(|folder| trusted[folder]["enabledMcpjsonServers"] == json!(["kangentic"]))
    );
    let writes = computer.disk.count("write");
    trust.ensure_spawn_config("/p/a", None).await.unwrap();
    assert_eq!(computer.disk.count("write"), writes);
}

/// Somebody has the lock, and has only just taken it.
fn hold_the_lock(computer: &Computer) {
    computer
        .disk
        .put_folder_at(&format!("{STATE}.lock"), RECORDED_AT_MS);
}

/// The case of a lock that never comes is that of `claude-json-lock.test.ts`.
#[tokio::test(start_paused = true)]
async fn writes_nothing_without_the_lock() {
    let (computer, _) = with_login();
    computer.disk.put(&transcript("/p/old", "c-1"), "one");
    hold_the_lock(&computer);
    let before = computer.disk.files();
    let (trust, _) = trust_of(&computer);
    trust.ensure_worktree_trust(WORKTREE, None).await.unwrap();
    trust.ensure_mcp_server_trust(WORKTREE).await.unwrap();
    let lock = ClaudeJsonLock::new(computer.machine.clone());
    let moved = migrate_claude_project_data(&computer.machine, &lock, "/p/old", "/p/new");
    moved.await.unwrap();
    assert_eq!(computer.disk.files(), before);
}

/// The sweep looks for the folder, waits for the lock, and looks again.
#[tokio::test(start_paused = true)]
async fn keeps_the_entry_of_a_worktree_that_came_back() {
    for comes_back in [true, false] {
        let (computer, _) = with_login();
        computer.disk.put_folder("/p/repo");
        let (trust, _) = trust_of(&computer);
        trust.ensure_worktree_trust(WORKTREE, None).await.unwrap();
        hold_the_lock(&computer);
        let start_again = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if comes_back {
                computer.disk.put_folder(WORKTREE);
            }
            computer.disk.remove_tree(&format!("{STATE}.lock")).unwrap();
        };
        let (dropped, ()) = tokio::join!(trust.sweep_removed_folder_entries(), start_again);
        assert_eq!(dropped.unwrap(), usize::from(!comes_back));
        assert_eq!(
            entries(&computer.disk, STATE)[WORKTREE].is_object(),
            comes_back
        );
    }
}

/// Claude changes the file while the app waits for the lock. The app reads it after that, so both changes stay.
#[tokio::test(start_paused = true)]
async fn keeps_what_claude_wrote_while_the_lock_was_waited_for() {
    let (computer, _) = with_login();
    let (trust, _) = trust_of(&computer);
    hold_the_lock(&computer);
    let claude_writes = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        computer
            .disk
            .put(STATE, r#"{"oauthAccount":{"id":"new"},"numStartups":7}"#);
        computer.disk.remove_tree(&format!("{STATE}.lock")).unwrap();
    };
    let (started, ()) = tokio::join!(trust.ensure_spawn_config(WORKTREE, None), claude_writes);
    started.unwrap();
    let state: Value = serde_json::from_str(&computer.disk.files()[STATE]).unwrap();
    assert_eq!(state["oauthAccount"], json!({ "id": "new" }));
    assert_eq!(state["numStartups"], json!(7));
    assert_eq!(
        state["projects"][WORKTREE]["hasTrustDialogAccepted"],
        json!(true)
    );
}

/// The first look at every folder is over before the lock is asked for, so a long list keeps no start waiting.
#[tokio::test(start_paused = true)]
async fn looks_for_gone_folders_without_the_lock() {
    let (computer, _) = with_login();
    computer.disk.put_folder(WORKTREE);
    let (trust, _) = trust_of(&computer);
    trust.ensure_worktree_trust(WORKTREE, None).await.unwrap();
    hold_the_lock(&computer);
    let start = tokio::time::Instant::now();
    assert_eq!(trust.sweep_removed_folder_entries().await.unwrap(), 0);
    assert_eq!(start.elapsed(), Duration::ZERO);
}

/// `Move` of `fixtures/record/claude-files.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Move {
    from: String,
    to: String,
    config_dir: Option<String>,
}

fn transcript(project: &str, id: &str) -> String {
    let slug = claude_project_slug(project);
    format!("/home/dev/.claude/projects/{slug}/{id}.jsonl")
}

async fn migrate(computer: &Computer, from: &str, to: &str) {
    let lock = ClaudeJsonLock::new(computer.machine.clone());
    let moved = migrate_claude_project_data(&computer.machine, &lock, from, to);
    moved.await.unwrap();
}

#[tokio::test]
async fn takes_claudes_data_along_when_a_project_moves() {
    for (fixture, platform) in [
        ("claude-relocation-linux", Platform::Linux),
        ("claude-relocation-windows", Platform::Windows),
    ] {
        for case in load(fixture) {
            let asked: Move = case.argument(0);
            let computer = computer(FakeDisk::of(&case), platform, asked.config_dir.as_deref());
            migrate(&computer, &asked.from, &asked.to).await;
            case.assert_files(&computer.disk.files());
        }
    }
    // The recorder cannot rename a folder. This is the first case of `claude-project-relocation.test.ts`, and the one of
    // a project behind a link whose old folder is gone.
    let computer = Computer::linux(FakeDisk::default());
    let disk = &computer.disk;
    disk.put_folder("/physical/new");
    disk.put_link("/linked", "/physical");
    disk.put(
        STATE,
        json!({ "projects": { "/physical/old": { "a": 1 }, "/linked/old/x": {} } }).to_string(),
    );
    disk.put(&transcript("/physical/old", "c-1"), "one");
    migrate(&computer, "/linked/old", "/linked/new").await;
    let moved = json!({ "/physical/new": { "a": 1 }, "/linked/new/x": {} });
    assert_eq!(entries(disk, STATE), moved);
    assert_eq!(disk.files()[&transcript("/physical/new", "c-1")], "one");
    assert!(
        !disk
            .files()
            .contains_key(&transcript("/physical/old", "c-1"))
    );
}

/// Each folder fails by itself, and `.claude.json` is rewritten after them.
#[tokio::test]
async fn a_folder_that_cannot_be_moved_does_not_stop_the_rest_of_claudes_data() {
    let computer = Computer::linux(FakeDisk::default());
    let disk = &computer.disk;
    let tree = "/p/old/.kangentic/worktrees/task-1";
    let moved_tree = "/p/new/.kangentic/worktrees/task-1";
    disk.put_folder(moved_tree);
    disk.put(
        STATE,
        json!({ "projects": { "/p/old": { "a": 1 }, tree: { "b": 2 } } }).to_string(),
    );
    disk.put(&transcript("/p/old", "c-1"), "one");
    disk.put(&transcript(tree, "c-2"), "two");
    let held = format!(
        "/home/dev/.claude/projects/{}",
        claude_project_slug("/p/old")
    );
    disk.fail("rename", &held, ErrorKind::PermissionDenied);
    migrate(&computer, "/p/old", "/p/new").await;
    let files = disk.files();
    assert_eq!(files[&transcript("/p/old", "c-1")], "one");
    assert_eq!(files[&transcript(moved_tree, "c-2")], "two");
    assert!(!files.contains_key(&transcript(tree, "c-2")));
    let moved = json!({ "/p/new": { "a": 1 }, moved_tree: { "b": 2 } });
    assert_eq!(entries(disk, STATE), moved);
}

/// Windows has one folder for both spellings, so the conversations are already where they go.
#[tokio::test]
async fn keeps_the_conversations_of_a_project_that_only_changed_its_case() {
    let (old, new) = (r"C:\p\old-app", r"C:\p\Old-App");
    let folder = |project: &str| {
        let slug = claude_project_slug(project);
        format!("C:/Users/dev/.claude/projects/{slug}")
    };
    let computer = computer(FakeDisk::default(), Platform::Windows, None);
    let disk = &computer.disk;
    disk.put(&format!("{}/c-1.jsonl", folder(old)), "one");
    disk.put_link(&folder(new), &folder(old));
    let before = disk.files();
    migrate(&computer, old, new).await;
    assert_eq!(disk.files(), before);
}

/// `Gone` of `fixtures/record/claude-files.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Gone {
    paths: Option<Vec<String>>,
    config_dir: Option<String>,
    place: Option<String>,
}

fn is_gone(computer: &Computer, paths: &[String], place: Option<&CliPlace>) -> Value {
    let (machine, locator) = (&computer.machine, &computer.locator);
    let gone = prove_claude_conversation_gone(machine, locator, MISSING, paths, "/repo/sub", place);
    json!([gone, claude_running_home_may_hold(machine, MISSING, place)])
}

const MISSING: &str = "2451ea6b-0035-47a3-bf0c-d2371074312c";

#[test]
fn proves_a_conversation_gone() {
    let recorded = format!("/home/dev/.claude/projects/-repo/{MISSING}.jsonl");
    for (fixture, platform) in [
        ("claude-gone-linux", Platform::Linux),
        ("claude-gone-windows", Platform::Windows),
    ] {
        for case in load(fixture) {
            let asked: Gone = case.argument(0);
            let computer = computer(FakeDisk::of(&case), platform, asked.config_dir.as_deref());
            let paths = asked.paths.unwrap_or_else(|| vec![recorded.clone()]);
            let place = place_of(asked.place.as_deref());
            case.assert_returns(&is_gone(&computer, &paths, place.as_ref()));
        }
    }
    // The cases of `conversation-gone.test.ts` that take a link, or a folder that cannot be read.
    let paths = [recorded];
    let (projects, linked) = (
        "/home/dev/.claude/projects",
        "/home/dev/.claude/projects/-linked",
    );
    let proven = json!([{ "gone": true }, false]);
    let refused = |step: &str| json!([{ "gone": false, "refusedBy": step }, true]);
    let with_link = |target: &str| {
        let computer = Computer::linux(FakeDisk::default());
        computer.disk.put(&format!("{projects}/-other/x.jsonl"), "");
        computer.disk.put("/elsewhere/a-file", "");
        computer
            .disk
            .put(&format!("/elsewhere/holds/{MISSING}.jsonl"), "");
        computer.disk.put_link(linked, target);
        computer
    };
    assert_eq!(
        is_gone(&with_link("/elsewhere/a-file"), &paths, None),
        proven
    );
    let holds = refused("running_home");
    assert_eq!(is_gone(&with_link("/elsewhere/holds"), &paths, None), holds);
    let denied = ErrorKind::PermissionDenied;
    let computer = with_link("/elsewhere/a-file");
    let inside = format!("{projects}/-other/{MISSING}.jsonl");
    computer.disk.fail("stat", &inside, denied);
    assert_eq!(is_gone(&computer, &paths, None), holds);
    let computer = with_link("/elsewhere/a-file");
    computer.disk.fail("list", projects, denied);
    assert_eq!(is_gone(&computer, &paths, None), refused("root_unreadable"));
    // A network drive that is offline, or a distro that does not answer, proves nothing.
    for offline in [
        ErrorKind::HostUnreachable,
        ErrorKind::NetworkUnreachable,
        ErrorKind::NetworkDown,
        ErrorKind::TimedOut,
    ] {
        let computer = with_link("/elsewhere/a-file");
        computer.disk.fail("stat", &paths[0], offline);
        let answer = is_gone(&computer, &paths, None);
        assert_eq!(answer[0], refused("recorded_path")[0], "{offline}");
        let computer = with_link("/elsewhere/a-file");
        computer.disk.fail("stat", projects, offline);
        let answer = is_gone(&computer, &paths, None);
        assert_eq!(answer, refused("root_unreadable"), "{offline}");
    }
}

#[test]
fn describes_a_conversation_that_was_refused() {
    for (fixture, platform) in [
        ("claude-resume-facts-linux", Platform::Linux),
        ("claude-resume-facts-darwin", Platform::MacOs),
        ("claude-resume-facts-windows", Platform::Windows),
    ] {
        for case in load(fixture) {
            let computer = computer(FakeDisk::of(&case), platform, None);
            let place = place_of(case.argument::<Option<String>>(1).as_deref());
            let path: String = case.argument(0);
            let cwd = case.raw_argument(2).and_then(Value::as_str);
            let (machine, locator) = (&computer.machine, &computer.locator);
            case.assert_returns(&describe_claude_resume_transcript(
                machine,
                locator,
                &path,
                cwd.unwrap_or("/repo/sub"),
                place.as_ref(),
            ));
        }
    }
    for case in load("claude-resume-long") {
        let computer = Computer::linux(FakeDisk::default());
        let text = " ".repeat(case.argument(0)) + &case.argument::<String>(1);
        let path = "/s/long.jsonl";
        computer.disk.put(path, text);
        let (machine, locator) = (&computer.machine, &computer.locator);
        case.assert_returns(&describe_claude_resume_transcript(
            machine, locator, path, "/repo", None,
        ));
    }
}

/// A host that keeps what it is asked and answers what a test told it to.
struct FakeHost {
    files: BTreeMap<String, String>,
    requests: Mutex<Vec<Value>>,
    patch: Result<JsonPatchResult, String>,
    ran: Option<HostCommandResult>,
}

impl FakeHost {
    fn new(files: &BTreeMap<String, String>) -> Self {
        Self {
            files: files.clone(),
            requests: Mutex::default(),
            patch: Ok(JsonPatchResult {
                applied: true,
                changed: true,
                reason: None,
            }),
            ran: None,
        }
    }

    fn ask(&self, request: Value) {
        self.requests.lock().unwrap().push(request);
    }

    fn place(self: &Arc<Self>) -> SshCliPlace {
        SshCliPlace {
            host_id: "host-a".to_owned(),
            home: "/home/dev".to_owned(),
            shell_name: "sh".to_owned(),
            local_home: "/mirror/home".to_owned(),
            roots: vec![SshRoot {
                local: "/mirror/api".to_owned(),
                host: "/srv/api".to_owned(),
            }],
            linux_cli_path: None,
            files: Some(PlaceFiles(Arc::clone(self) as _)),
        }
    }
}

fn dropped(message: &str) -> NodeError {
    NodeError {
        message: message.to_owned(),
        code: None,
    }
}

impl SshPlaceFiles for FakeHost {
    fn read_file<'a>(&'a self, host_path: &'a str) -> HostAnswer<'a, HostFileContent> {
        self.ask(json!(host_path));
        let content = self.files.get(&format!("/host{host_path}")).cloned();
        Box::pin(async move {
            Ok(HostFileContent {
                exists: content.is_some(),
                content,
            })
        })
    }

    fn json_patch(&self, request: JsonPatchRequest) -> HostAnswer<'_, JsonPatchResult> {
        self.ask(json!(request));
        Box::pin(async { self.patch.clone().map_err(|message| dropped(&message)) })
    }

    fn run_command(&self, request: HostCommandRequest) -> HostAnswer<'_, HostCommandResult> {
        self.ask(json!(request));
        Box::pin(async { self.ran.clone().ok_or_else(|| dropped("dropped")) })
    }

    fn write_files(&self, _files: Vec<HostFileWrite>) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!("nothing here writes on a host")
    }

    fn remove_files(
        &self,
        _paths: Vec<String>,
        _expect: Option<IndexMap<String, String>>,
    ) -> HostAnswer<'_, HostFilesChanged> {
        unreachable!("nothing here removes on a host")
    }

    fn path_presence(&self, _paths: Vec<String>) -> HostAnswer<'_, Vec<PathPresence>> {
        unreachable!("nothing here asks a host for a path")
    }

    fn is_command_not_started(&self, _error: &str) -> bool {
        false
    }
}

/// `Host` of `fixtures/record/claude-files.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnHost {
    path: String,
    result: Option<JsonPatchResult>,
    failure: Option<String>,
    #[serde(default)]
    without_connection: bool,
}

#[tokio::test]
async fn trusts_a_folder_on_a_host() {
    for case in load("claude-host-patch") {
        let (directory, home): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&remote_claude_spawn_patch(&directory, &home));
    }
    trusts_on_a_host("claude-host-config", Platform::Linux).await;
    trusts_on_a_host("claude-host-config-windows", Platform::Windows).await;
    trusts_on_a_host("newer/claude-host-tree", Platform::Linux).await;
    trusts_on_a_host("newer/claude-host-tree-windows", Platform::Windows).await;
}

async fn trusts_on_a_host(fixture: &str, platform: Platform) {
    for case in load(fixture) {
        let asked: OnHost = case.argument(0);
        let mut host = FakeHost::new(case.files());
        host.patch = match (asked.failure, asked.result) {
            (Some(failure), _) => Err(failure),
            (None, Some(result)) => Ok(result),
            (None, None) => host.patch,
        };
        let host = Arc::new(host);
        let mut place = host.place();
        if asked.without_connection {
            place.files = None;
        }
        if platform.is_windows() {
            place.local_home = r"C:\mirror\home".to_owned();
            place.roots[0].local = r"C:\mirror\api".to_owned();
        }
        let computer = computer(FakeDisk::of(&case), platform, None);
        let trusted =
            ensure_remote_claude_spawn_config(&computer.machine, &asked.path, &place).await;
        let error = trusted.err().map(|error| error.to_string());
        let requests = &*host.requests.lock().unwrap();
        case.assert_returns(&json!({ "requests": requests, "error": error }));
        case.assert_files(&computer.disk.files());
    }
}

#[tokio::test]
async fn asks_a_host_whether_a_conversation_is_gone() {
    for case in load("claude-host-gone") {
        let mut host = FakeHost::new(&BTreeMap::new());
        host.ran = case.argument(2);
        let host = Arc::new(host);
        let (id, paths): (String, Vec<String>) = (case.argument(0), case.argument(1));
        let gone = prove_claude_conversation_gone_on_host(&id, &paths, &host.place()).await;
        let requests = &*host.requests.lock().unwrap();
        case.assert_returns(&json!({ "gone": gone, "requests": requests }));
    }
}

/// The folder of a project on a host is trusted on the host. No file of this computer stands for it.
#[tokio::test]
async fn trusts_a_folder_of_a_host_on_the_host() {
    let bench = ClaudeBench::linux();
    let adapter = bench.adapter();
    let host = Arc::new(FakeHost::new(&BTreeMap::new()));
    let place = CliPlace::Ssh(host.place());
    adapter
        .ensure_trust("/mirror/api", Some(&place))
        .await
        .unwrap();
    assert!(!host.requests.lock().unwrap().is_empty());
    assert!(!bench.bench.disk.files().contains_key(STATE));

    let mut unconnected = host.place();
    unconnected.files = None;
    let unconnected = CliPlace::Ssh(unconnected);
    let trusted = adapter.ensure_trust("/mirror/api", Some(&unconnected));
    assert!(trusted.await.is_err());
}

/// A copy of settings that the host no longer has must go. One that cannot be removed is a failure.
#[tokio::test]
async fn says_when_an_old_copy_of_settings_of_a_host_cannot_be_removed() {
    let computer = Computer::linux(FakeDisk::default());
    let copy = "/mirror/home/.claude/settings.json";
    computer.disk.put(copy, "{}");
    computer
        .disk
        .fail("remove", copy, ErrorKind::PermissionDenied);
    let host = Arc::new(FakeHost::new(&BTreeMap::new()));
    let trusted =
        ensure_remote_claude_spawn_config(&computer.machine, "/mirror/api", &host.place()).await;
    assert!(trusted.is_err());
}

/// A preview changes entries below its own folder only. A list where the projects belong has none, so the file stays.
#[tokio::test]
async fn a_preview_leaves_a_file_whose_projects_are_a_list() {
    let computer = Computer::linux(FakeDisk::default());
    computer.disk.put(STATE, r#"{"projects":[]}"#);
    let (trust, _) = trust_of(&computer);
    trust.change_only_below("/data-preview");
    trust
        .ensure_worktree_trust("/data-preview/clone", None)
        .await
        .unwrap();
    assert_eq!(computer.disk.count("write"), 0);
    assert_eq!(computer.disk.files()[STATE], r#"{"projects":[]}"#);
}

/// A lock that somebody holds only leaves the write out. One that cannot be made at all is a failure.
#[tokio::test(start_paused = true)]
async fn says_when_the_lock_of_claudes_file_cannot_be_made() {
    let computer = Computer::linux(FakeDisk::default());
    computer.disk.put(STATE, "{}");
    let lock = format!("{STATE}.lock");
    computer
        .disk
        .fail("mkdir", &lock, ErrorKind::ReadOnlyFilesystem);
    let (trust, _) = trust_of(&computer);
    let failure = trust.ensure_worktree_trust("/p/repo", None).await;
    assert!(
        matches!(failure, Err(ClaudeTrustError::Lock(_))),
        "{failure:?}"
    );
    assert_eq!(computer.disk.files()[STATE], "{}");
}

/// The home a path was reported in is another one than Claude runs in now, and it cannot be listed.
#[test]
fn proves_nothing_about_a_reported_home_that_cannot_be_listed() {
    let computer = Computer::linux(FakeDisk::default());
    let projects = "/other-home/projects";
    computer.disk.put(&format!("{projects}/-other/x.jsonl"), "");
    computer
        .disk
        .fail("list", projects, ErrorKind::PermissionDenied);
    let paths = [format!("{projects}/-repo/{MISSING}.jsonl")];
    assert_eq!(
        is_gone(&computer, &paths, None),
        json!([{ "gone": false, "refusedBy": "root_unreadable" }, false])
    );
}
