//! Which folders of a project cleanup takes away. The recorder cannot run the original past a removal, so these are
//! cases of its own tests: `resource-cleanup`, `prune-orphaned-dirs`, `orphan-sweep-refusal-report`,
//! `project-folder-sweep` and `task-session-folder-cleanup`. Three have no test there and follow its code:
//! `a_file_among_the_folders_stays`, `a_link_among_the_folders_stays_and_does_not_count` and
//! `a_project_is_cleaned_in_order`.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_analytics::outside;
use kangentic_mobile_bridge_relay::uploads::files::UploadFiles;
use kangentic_mobile_bridge_relay::uploads::sweep::{DeletingTree, SweepOutside, TreeDeletion};
use kangentic_shared_types::Session;
use kangentic_transition_engine::cleanup::resource_cleanup::Uploads;
use serde_json::{Value, json};

use crate::cleanup_world::{NOW_MS, PROJECT, World, owned};
use crate::harness::{Written, assert_written, wait_for};

const HOUR_MS: u64 = 60 * 60_000;
const DAY_MS: u64 = 24 * HOUR_MS;
/// Numbers, as the app names a worktree. A folder with another name could be somebody's own checkout.
const FIVE: [&str; 5] = ["1", "2", "3", "4", "5"];

fn path_of(kind: &str, name: &str) -> String {
    format!("{PROJECT}/.kangentic/{kind}/{name}")
}

/// A task that is being worked on. `values` are more columns, as SQL.
fn task(id: &str, columns: &str, values: &str) -> String {
    format!(
        "INSERT INTO tasks (id, display_id, title, position, created_at, updated_at, swimlane_id{columns}) \
         VALUES ('{id}', (SELECT COALESCE(MAX(display_id), 100) + 1 FROM tasks), 'Task {id}', 0, 't', 't', \
         (SELECT id FROM swimlanes WHERE role IS NULL LIMIT 1){values})"
    )
}

/// Task 5, in To Do.
fn to_do(id: &str, columns: &str, values: &str) -> String {
    format!(
        "INSERT INTO tasks (id, display_id, title, position, created_at, updated_at, swimlane_id{columns}) \
         VALUES ('{id}', 5, 'Task {id}', 0, 't', 't', (SELECT id FROM swimlanes WHERE role = 'todo'){values})"
    )
}

fn world_with(rows: &[String], kind: &str, names: &[&str]) -> Rc<World> {
    let world = World::with_rows(rows);
    add_folders(&world, kind, names, DAY_MS);
    world
}

fn add_folders(world: &World, kind: &str, names: &[&str], age_ms: u64) {
    for name in names {
        world.disk.add_folder(&path_of(kind, name), NOW_MS - age_ms);
    }
}

fn prune(world: &Rc<World>) -> Vec<Value> {
    wait_for(
        world
            .cleanup()
            .prune_orphaned_folders(PROJECT, &HashSet::new()),
    )
    .unwrap();
    world.log.take()
}

fn set_aside(kind: &str, name: &str) -> Value {
    json!(["set-aside", kind, path_of(kind, name)])
}

fn cleared(name: &str) -> Value {
    json!(["clear-links", path_of("worktrees", name)])
}

fn deleted(name: &str) -> Value {
    json!(["delete", path_of("sessions", name)])
}

fn session(id: &str, task_id: &str) -> Session {
    serde_json::from_value(json!({
        "id": id, "taskId": task_id, "projectId": "p", "pid": null, "status": "running", "shell": "bash",
        "cwd": PROJECT, "startedAt": "t", "exitCode": null, "resuming": false, "agentSessionId": null,
    }))
    .unwrap()
}

#[test]
fn each_kind_of_orphan_goes_its_own_way() {
    let world = World::with_rows(&[]);
    for kind in ["worktrees", "sessions", "tasks", "artifacts"] {
        add_folders(&world, kind, &["7"], DAY_MS);
    }
    let expected = [
        cleared("7"),
        set_aside("worktrees", "7"),
        deleted("7"),
        set_aside("tasks", "7"),
        set_aside("artifacts", "7"),
    ];
    assert_eq!(prune(&world), expected);
    // There is nothing to read the second time.
    assert_eq!(prune(&world), Vec::<Value>::new());
}

#[test]
fn a_folder_that_cannot_be_moved_is_not_deleted() {
    let world = world_with(&[], "worktrees", &["7"]);
    world.is_move_refused.set(true);
    assert_eq!(prune(&world), [cleared("7"), set_aside("worktrees", "7")]);
    assert!(world.disk.holds(&path_of("worktrees", "7")));
}

#[test]
fn a_file_among_the_folders_stays() {
    let world = world_with(&[], "tasks", &["old"]);
    let file = path_of("tasks", "notes.txt");
    world
        .disk
        .add_files(&BTreeMap::from([(file.clone(), String::new())]));
    assert_eq!(prune(&world), [set_aside("tasks", "old")]);
    assert!(world.disk.holds(&file));
}

#[test]
fn a_link_among_the_folders_stays_and_does_not_count() {
    for kind in ["worktrees", "sessions"] {
        let world = World::with_rows(&[]);
        for name in FIVE {
            world.disk.link(&path_of(kind, name));
        }
        // Five orphans would be refused and reported.
        assert_eq!(prune(&world), Vec::<Value>::new());
        assert!(world.reports.take().is_empty());
        assert!(world.disk.holds(&path_of(kind, "1")));
    }
}

#[test]
fn a_sweep_of_most_of_a_folder_is_refused() {
    let rows = [task(
        "kept-task",
        ", worktree_path",
        ", '/repo/.kangentic/worktrees/kept'",
    )];
    let world = world_with(&rows, "tasks", &["kept-task", "a", "b", "c", "d", "e"]);
    add_folders(&world, "sessions", &["dead-session"], DAY_MS);
    assert_eq!(prune(&world), [deleted("dead-session")]);
    assert_eq!(world.reports.take().len(), 1);

    let world = world_with(&[], "tasks", &["a", "b", "c", "d"]);
    assert_eq!(prune(&world).len(), 4);
    assert!(world.reports.take().is_empty());

    let rows = FIVE.map(|id| task(id, "", ""));
    let world = world_with(&rows, "tasks", &FIVE);
    add_folders(&world, "tasks", &["v", "w", "x", "y", "z"], DAY_MS);
    assert_eq!(prune(&world).len(), 5);
    assert!(world.reports.take().is_empty());
}

#[test]
fn a_refusal_is_reported_once_for_each_kind_of_folder() {
    let world = world_with(&[], "tasks", &FIVE);
    add_folders(&world, "worktrees", &FIVE, DAY_MS);
    let cleanup = world.cleanup();
    for _ in 0..2 {
        wait_for(cleanup.prune_orphaned_folders(PROJECT, &HashSet::new())).unwrap();
    }
    // The counts are worked out for the one report only.
    assert_eq!(
        world.log.take(),
        [json!(["git", "worktree", "list", "--porcelain"])]
    );
    let reports = world.reports.take();
    let folders: Vec<&String> = reports
        .iter()
        .map(|(_, details)| &details.tags["folder"])
        .collect();
    assert_eq!(folders, ["worktree", "task"]);
    let (message, details) = &reports[1];
    assert_eq!(message, "Refused an orphan sweep of most of a task folder");
    assert_eq!(
        json!(details.tags),
        json!({ "source": "orphan_sweep_refused", "folder": "task" })
    );
    let fingerprint = details.fingerprint.as_deref().unwrap();
    assert_eq!(fingerprint, ["orphan-sweep-refused", "task"]);
    assert_eq!(details.level, ReportLevel::Warning);
    // A new run of the app reports it again.
    prune(&world);
    assert_eq!(world.reports.take().len(), 2);
}

fn reported_sweep(world: &Rc<World>) -> Value {
    prune(world);
    let reports = world.reports.take();
    assert_eq!(reports.len(), 1);
    json!(reports[0].1.contexts["orphan_sweep"])
}

#[test]
fn a_report_says_how_old_the_newest_orphan_is() {
    let ages = [
        (HOUR_MS / 2, "<1h"),
        (2 * HOUR_MS, "1-24h"),
        (23 * HOUR_MS, "1-24h"),
        (25 * HOUR_MS, "1-7d"),
        (8 * DAY_MS, "7-30d"),
        (31 * DAY_MS, ">30d"),
    ];
    for (age_ms, bucket) in ages {
        let world = World::with_rows(&[]);
        add_folders(&world, "tasks", &FIVE, age_ms);
        let expected =
            json!({ "orphans": 5, "directories": 5, "newest_orphan_age": bucket, "tasks": "0" });
        assert_eq!(reported_sweep(&world), expected);
    }
    let world = World::with_rows(&[]);
    add_folders(&world, "tasks", &FIVE, 40 * DAY_MS);
    add_folders(&world, "tasks", &["3"], 2 * HOUR_MS);
    assert_eq!(reported_sweep(&world)["newest_orphan_age"], "1-24h");
}

#[test]
fn a_report_says_how_many_tasks_there_are() {
    let counts = [
        (0, "0"),
        (1, "1-4"),
        (4, "1-4"),
        (5, "5-19"),
        (19, "5-19"),
        (20, "20-99"),
        (99, "20-99"),
        (100, ">=100"),
    ];
    for (count, bucket) in counts {
        for kind in ["worktrees", "sessions", "tasks", "artifacts"] {
            let rows: Vec<String> = (0..count)
                .map(|index| {
                    let archived_at = if index < count / 2 { "'t'" } else { "NULL" };
                    task(
                        &format!("row-{index}"),
                        ", archived_at",
                        &format!(", {archived_at}"),
                    )
                })
                .collect();
            let world = world_with(&rows, kind, &FIVE);
            assert_eq!(reported_sweep(&world)["tasks"], bucket);
        }
    }
}

/// A folder's `.git` file and the mark it leads to.
fn mark(world: &World, name: &str, mark: &str) {
    let admin = format!("{PROJECT}/.git/worktrees/{name}");
    world.disk.add_files(&BTreeMap::from([
        (
            format!("{}/.git", path_of("worktrees", name)),
            format!("gitdir: {admin}\n"),
        ),
        (format!("{admin}/kangentic-task"), format!("{mark}\n")),
    ]));
}

#[test]
fn a_report_says_what_the_orphaned_worktrees_are() {
    let rows = [
        task(
            "task-live",
            ", worktree_path",
            ", '/repo/.kangentic/worktrees/900'",
        ),
        task("task-unnamed", ", worktree_path", ", '/'"),
        task("task-known", ", worktree_folder", ", '1'"),
    ];
    let names = [
        "1",
        "2",
        "3",
        "fix-acme-billing-1a2b3c4d",
        "fix-acme-invoices-5e6f7a8b",
        "4",
        "900",
    ];
    let world = world_with(&rows, "worktrees", &names);
    mark(&world, "2", "task-known");
    mark(&world, "4", "task-of-another-board");
    let listed = ["1", "2", "4"].map(|name| format!("worktree {}\n\n", path_of("worktrees", name)));
    world.listing.replace(Some(listed.concat()));
    let expected = json!({
        "orphans": 5, "directories": 7, "newest_orphan_age": "1-7d", "tasks": "1-4", "rows_with_path": 2,
        "rows_unnamed": 1, "orphans_in_worktree_folder": 1, "orphans_numbered": 3, "orphans_named": 2,
        "orphans_listed_by_git": 2, "orphans_marked": 1, "kept_marked_elsewhere": 1, "kept_mark_unreadable": 0,
        "kept_foreign": 0,
    });
    assert_eq!(reported_sweep(&world).to_string(), expected.to_string());
    for name in names {
        assert!(world.disk.holds(&path_of("worktrees", name)));
    }
}

#[test]
fn worktrees_marked_for_another_board_count_on_neither_side() {
    let world = world_with(&[], "worktrees", &FIVE);
    for index in 0..6 {
        let name = format!("other-{index}");
        add_folders(&world, "worktrees", &[&name], DAY_MS);
        mark(&world, &name, &format!("task-of-another-board-{index}"));
    }
    let sweep = reported_sweep(&world);
    assert_eq!(
        (&sweep["orphans"], &sweep["directories"]),
        (&json!(5), &json!(11))
    );
    assert_eq!(
        (
            &sweep["kept_marked_elsewhere"],
            &sweep["kept_mark_unreadable"]
        ),
        (&json!(6), &json!(0))
    );

    // With no more of them than that, the marked ones stay and the rest goes.
    let world = world_with(&[], "worktrees", &["7", "8"]);
    mark(&world, "8", "task-of-another-board");
    assert_eq!(prune(&world), [cleared("7"), set_aside("worktrees", "7")]);
}

/// The question for the list of worktrees.
fn listed() -> Value {
    json!(["git", "worktree", "list", "--porcelain"])
}

/// A checkout that somebody made.
fn add_checkout(world: &World, name: &str) {
    add_folders(world, "worktrees", &[name], DAY_MS);
    let pointer = format!("{}/.git", path_of("worktrees", name));
    let text = format!("gitdir: {PROJECT}/.git/worktrees/{name}\n");
    world.disk.add_files(&BTreeMap::from([(pointer, text)]));
}

#[test]
fn checkouts_that_somebody_made_count_on_neither_side() {
    let others = ["o-0", "o-1", "o-2", "o-3", "o-4", "o-5"];
    let world = world_with(&[], "worktrees", &["1", "2"]);
    for name in others {
        add_checkout(&world, name);
    }
    let expected = [
        cleared("1"),
        set_aside("worktrees", "1"),
        cleared("2"),
        set_aside("worktrees", "2"),
    ];
    assert_eq!(prune(&world), expected);

    // Five of five are refused, and would be fewer than half with the six counted in.
    add_folders(&world, "worktrees", &FIVE, DAY_MS);
    let sweep = reported_sweep(&world);
    assert_eq!(
        (
            &sweep["orphans"],
            &sweep["directories"],
            &sweep["kept_foreign"]
        ),
        (&json!(5), &json!(11), &json!(6))
    );
    for name in others.into_iter().chain(FIVE) {
        assert!(world.disk.holds(&path_of("worktrees", name)), "{name}");
    }
}

/// One slow git must not hold an open once for each folder.
#[test]
fn git_is_asked_once_for_a_sweep_and_only_about_names_that_are_not_ours() {
    let of_ours = world_with(&[], "worktrees", &["7", "7-1a2b3c4d", "fix-1a2b3c4d"]);
    assert!(!prune(&of_ours).contains(&listed()));

    // The report of a refused sweep needs the list too.
    for listing in [Some(String::new()), None] {
        let world = world_with(&[], "worktrees", &["a", "b", "c", "d", "e"]);
        world.listing.replace(listing.clone());
        assert_eq!(prune(&world), [listed()]);
        let counts = json!(world.reports.take()[0].1.contexts["orphan_sweep"]);
        let expected = listing.map_or_else(|| json!("unknown"), |_| json!(0));
        assert_eq!(counts["orphans_listed_by_git"], expected);
    }
}

/// Nobody can say that such a folder is empty of work, so it stays.
#[test]
fn a_folder_the_system_lets_nobody_ask_about_stays() {
    let written = Written::listen();
    let world = world_with(&[], "worktrees", &["fix", "notes", "spike"]);
    world
        .disk
        .forbid(&format!("{}/.git", path_of("worktrees", "spike")));
    // Git lists this one, and its real path cannot be read. What git wrote is then put in this system's form.
    let as_git_wrote_it = path_of("worktrees", "./fix/login");
    world.disk.forbid(&as_git_wrote_it);
    let listing = format!("worktree {as_git_wrote_it}\n\n");
    world.listing.replace(Some(listing));
    let expected = [listed(), cleared("notes"), set_aside("worktrees", "notes")];
    assert_eq!(prune(&world), expected);
    let lines = written.take();
    for kept in [
        "fix: it holds a git worktree Kangentic did not make",
        "spike: it has a .git, and Kangentic does not use that name",
    ] {
        let line = format!("INFO [RESOURCE_CLEANUP] Kept worktree directory {kept}");
        assert_written(&lines, &line);
    }
}

/// A `.git` that is a link to a folder on a drive that is not there.
#[test]
fn a_checkout_whose_git_folder_is_a_link_to_nowhere_stays() {
    let world = world_with(&[], "worktrees", &["spike"]);
    let entry = format!("{}/.git", path_of("worktrees", "spike"));
    world.disk.link(&entry);
    world.disk.refuse_stat(&entry);
    assert_eq!(prune(&world), Vec::<Value>::new());
}

/// The project moved, and a file lies where its folder was. The system then says that the old path goes through a
/// file, and not that it is gone.
#[test]
fn a_worktree_of_a_moved_project_stays_when_a_file_took_the_old_place() {
    let world = world_with(&[], "worktrees", &["fix", "fix/login"]);
    let file = ("/old".to_owned(), String::new());
    world.disk.add_files(&BTreeMap::from([file]));
    let listing = "worktree /old/.kangentic/worktrees/fix/login\n\n";
    world.listing.replace(Some(listing.to_owned()));
    assert_eq!(prune(&world), [listed()]);
}

/// The folders here only stand in for the ones of the host.
#[test]
fn a_project_on_a_host_keeps_what_git_lists_there_or_cannot_say() {
    let names = ["7", "fix", "notes", "spike"];
    let world = world_with(&[], "worktrees", &names);
    world.is_on_host.set(true);
    let on_host = ["7", "spike", "fix/login"]
        .map(|name| format!("worktree /home/dev/project/.kangentic/worktrees/{name}\n\n"));
    world.listing.replace(Some(on_host.concat()));
    let expected = [
        listed(),
        cleared("7"),
        set_aside("worktrees", "7"),
        cleared("notes"),
        set_aside("worktrees", "notes"),
    ];
    assert_eq!(prune(&world), expected);

    let world = world_with(&[], "worktrees", &names);
    world.is_on_host.set(true);
    let expected = [listed(), cleared("7"), set_aside("worktrees", "7")];
    assert_eq!(prune(&world), expected);
}

#[test]
fn a_folder_that_something_names_stays() {
    let rows = [
        task(
            "task-1",
            ", worktree_path, session_id",
            ", '/repo/.kangentic/worktrees/my-task-abcd1234', 'pty-session-1'",
        ),
        task(
            "task-2",
            ", worktree_path",
            ", '\\REPO\\.kangentic\\worktrees\\spelled-differently'",
        ),
        task(
            "archived",
            ", worktree_path, archived_at",
            ", '/repo/.kangentic/worktrees/archived-task', 't'",
        ),
        // Only a recorded folder does not keep it.
        task("task-3", ", worktree_folder", ", 'left-behind-1a2b3c4d'"),
        "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at) \
         VALUES ('recorded', 'task-1', 'claude_agent', 'claude', '/repo', 't')"
            .to_owned(),
    ];
    let world = World::with_rows(&rows);
    let worktrees = [
        "42",
        "archived-task",
        "left-behind-1a2b3c4d",
        "my-task-abcd1234",
        "spare_0a1b2c3d",
        "spelled-differently",
    ];
    add_folders(&world, "worktrees", &worktrees, DAY_MS);
    world.held.borrow_mut().insert(path_of("worktrees", "42"));
    let sessions = [
        "dead",
        "kept-on-host",
        "live",
        "pty-session-1",
        "recorded",
        "task-1",
        "workflow",
    ];
    add_folders(&world, "sessions", &sessions, DAY_MS);
    world.sessions.replace(vec![session("live", "workflow")]);
    add_folders(&world, "tasks", &["archived", "gone", "task-1"], DAY_MS);
    add_folders(&world, "artifacts", &["archived", "gone", "task-1"], DAY_MS);
    let keep = HashSet::from(["kept-on-host".to_owned()]);
    wait_for(world.cleanup().prune_orphaned_folders(PROJECT, &keep)).unwrap();
    let expected = [
        cleared("left-behind-1a2b3c4d"),
        set_aside("worktrees", "left-behind-1a2b3c4d"),
        deleted("dead"),
        set_aside("tasks", "gone"),
        set_aside("artifacts", "gone"),
    ];
    assert_eq!(world.log.take(), expected);
}

#[test]
fn a_worktree_that_is_claimed_or_linked_stays() {
    let world = world_with(&[], "worktrees", &["1", "2", "3"]);
    let claimed = path_of("worktrees", "1");
    world.held_while_clearing.borrow_mut().insert(claimed);
    world
        .stuck_links
        .borrow_mut()
        .insert(path_of("worktrees", "3"));
    let expected = [
        cleared("1"),
        cleared("2"),
        set_aside("worktrees", "2"),
        cleared("3"),
    ];
    assert_eq!(prune(&world), expected);
}

#[test]
fn a_fresh_folder_and_one_that_cannot_be_read_stay() {
    let world = world_with(&[], "sessions", &["stale", "vanished"]);
    add_folders(&world, "sessions", &["fresh"], 10 * 60_000 - 1);
    add_folders(&world, "sessions", &["just-old-enough"], 10 * 60_000);
    world.disk.refuse_stat(&path_of("sessions", "vanished"));
    assert_eq!(
        prune(&world),
        [deleted("just-old-enough"), deleted("stale")]
    );
}

#[test]
fn a_folder_that_cannot_be_deleted_does_not_stop_the_rest() {
    let world = world_with(&[], "sessions", &["locked", "other"]);
    world
        .undeletable
        .borrow_mut()
        .insert(path_of("sessions", "locked"));
    assert_eq!(prune(&world), [deleted("locked"), deleted("other")]);
}

/// Two uploads from long ago, and what is deleted of them.
#[derive(Default)]
struct TwoUploads {
    deleted: Mutex<Vec<PathBuf>>,
}

const HELD_UPLOAD: &str = "kf12ot8g-heldheldheldheldheldhe";
const LEFT_UPLOAD: &str = "kf12ot8g-leftleftleftleftleftle";

impl outside::Files for TwoUploads {
    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        // Neither was ever pasted.
        Err(ErrorKind::NotFound.into())
    }
    fn write(&self, _: &Path, _: &str) -> io::Result<()> {
        unreachable!()
    }
    fn create_folder(&self, _: &Path) -> io::Result<()> {
        unreachable!()
    }
    fn rename(&self, _: &Path, _: &Path) -> io::Result<()> {
        unreachable!()
    }
}

impl UploadFiles for TwoUploads {
    fn names_in(&self, _: &Path) -> io::Result<Vec<String>> {
        Ok(vec![HELD_UPLOAD.to_owned(), LEFT_UPLOAD.to_owned()])
    }
    fn write_at(&self, _: &Path, _: u64, _: &[u8]) -> io::Result<()> {
        unreachable!()
    }
    fn remove_folder(&self, _: &Path) -> io::Result<()> {
        unreachable!()
    }
}

impl SweepOutside for TwoUploads {
    fn is_shutting_down(&self) -> bool {
        false
    }
    fn delete_tree<'a>(&'a self, folder: &'a Path) -> DeletingTree<'a> {
        self.deleted.lock().unwrap().push(folder.to_owned());
        Box::pin(async { Ok(TreeDeletion::Deleted) })
    }
}

/// A file that a phone is still sending or has just sent is held, and its folder is not old news.
#[test]
fn an_upload_that_is_still_held_survives_the_cleanup() {
    let world = World::with_rows(&[]);
    let uploads = Arc::new(TwoUploads::default());
    let mut cleanup = world.cleanup();
    cleanup.uploads = Uploads {
        files: uploads.clone(),
        outside: uploads.clone(),
        holds_folder: Arc::new(|name| name == HELD_UPLOAD),
    };
    wait_for(cleanup.clean(&owned(), &HashSet::new())).unwrap();
    let deleted = uploads.deleted.lock().unwrap();
    let names: Vec<_> = deleted
        .iter()
        .map(|path| path.file_name().unwrap())
        .collect();
    assert_eq!(names, [LEFT_UPLOAD]);
}

/// A folder that stays says why, so that one who finds it can tell.
#[test]
fn a_folder_that_cannot_be_taken_away_is_named_in_the_log() {
    let written = Written::listen();
    let world = world_with(&[], "worktrees", &["7"]);
    world
        .stuck_links
        .borrow_mut()
        .insert(path_of("worktrees", "7"));
    add_folders(&world, "sessions", &["vanished", "locked"], DAY_MS);
    world.disk.refuse_stat(&path_of("sessions", "vanished"));
    world
        .undeletable
        .borrow_mut()
        .insert(path_of("sessions", "locked"));
    prune(&world);
    let lines = written.take();
    for start in [
        "WARN [RESOURCE_CLEANUP] Kept worktree directory 7: a linked folder would not come out",
        "WARN [RESOURCE_CLEANUP] Skipping orphaned session directory (stat failed): vanished (code=",
        "WARN [RESOURCE_CLEANUP] Could not remove orphaned session directory: locked (code=",
    ] {
        let found = lines.iter().any(|line| line.starts_with(start));
        assert!(found, "{start}\nis not in\n{}", lines.join("\n"));
    }
}

fn clean_to_do(world: &Rc<World>) -> Vec<Value> {
    wait_for(world.cleanup().clean_to_do_tasks(PROJECT)).unwrap();
    world.log.take()
}

fn removed_by_git(name: &str) -> Value {
    json!([
        "git",
        "worktree",
        "remove",
        "--force",
        path_of("worktrees", name)
    ])
}

/// The end of a pass over the task `one`, which recorded no branch.
fn branch_deletion() -> [Value; 2] {
    [
        json!(["git", "worktree", "prune"]),
        json!(["git", "branch", "-D", "task-one-one"]),
    ]
}

#[test]
fn the_worktree_folders_of_a_reset_task_go() {
    let branch_check = json!(["git", "rev-parse", "--verify", "task-one-one"]);
    let churn = json!(["churn", path_of("worktrees", "5")]);
    let by_hand = json!(["delete", path_of("worktrees", "5")]);
    // Its row records nothing, but the folder of its number is there.
    let rows = [to_do("one", "", "")];
    let world = world_with(&rows, "worktrees", &["5"]);
    let mut expected = vec![branch_check, churn, cleared("5"), removed_by_git("5")];
    let after_git = expected.len();
    expected.extend(branch_deletion());
    assert_eq!(clean_to_do(&world), expected);
    assert!(!world.disk.holds(&path_of("worktrees", "5")));

    // Git will not, so it is deleted by hand, and the branch goes whether that works or not.
    expected.insert(after_git, by_hand);
    for is_undeletable in [false, true] {
        let world = world_with(&rows, "worktrees", &["5"]);
        world.failing_git.replace(vec!["remove"]);
        if is_undeletable {
            let folder = path_of("worktrees", "5");
            world.undeletable.borrow_mut().insert(folder);
        }
        assert_eq!(clean_to_do(&world), expected);
        assert_eq!(world.disk.holds(&path_of("worktrees", "5")), is_undeletable);
    }
}

#[test]
fn git_is_asked_once_for_the_branches_of_all_tasks() {
    let recorded = to_do("three", ", branch_name", ", 'b-three'");
    // The helper gives every task one number, and no two may have the same.
    let numbered = |task: String, number: &str| task.replace(", 5, ", number);
    let world = World::with_rows(&[
        to_do("one", "", ""),
        numbered(to_do("two", "", ""), ", 6, "),
        numbered(recorded, ", 7, "),
    ]);
    clean_to_do(&world);
    assert_eq!(
        world.looked_ahead.take(),
        [["task-one-one", "task-two-two"]]
    );
}

/// Kept from the original: a removal elsewhere takes only a folder right below the worktrees, and this one takes
/// what the row names.
#[test]
fn a_reset_task_loses_the_folder_its_row_names_wherever_it_is() {
    let folder = "/elsewhere/9";
    let world = World::with_rows(&[to_do("one", ", worktree_path", ", '/elsewhere/9'")]);
    world.disk.add_folder(folder, NOW_MS - DAY_MS);
    let mut expected = vec![
        json!(["git", "rev-parse", "--verify", "task-one-one"]),
        json!(["churn", folder]),
        json!(["clear-links", folder]),
        json!(["git", "worktree", "remove", "--force", folder]),
    ];
    expected.extend(branch_deletion());
    assert_eq!(clean_to_do(&world), expected);
    assert!(!world.disk.holds(folder));
}

fn whole_task() -> [String; 2] {
    [
        to_do(
            "one",
            ", session_id, worktree_path",
            ", 's', '/repo/.kangentic/worktrees/5'",
        ),
        "INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at) \
         VALUES ('s', 'one', 'claude_agent', 'claude', '/repo', 't')"
            .to_owned(),
    ]
}

#[test]
fn a_worktree_whose_link_stays_is_left_but_the_task_is_reset() {
    let world = world_with(&whole_task(), "worktrees", &["5"]);
    world
        .stuck_links
        .borrow_mut()
        .insert(path_of("worktrees", "5"));
    let log = clean_to_do(&world);
    assert!(log.contains(&cleared("5")));
    assert!(!log.contains(&removed_by_git("5")));
    assert_eq!(log[log.len() - 2..], branch_deletion());
    assert!(world.disk.holds(&path_of("worktrees", "5")));
    assert_eq!(world.tasks_left()[0]["worktree_path"], Value::Null);
}

#[test]
fn a_setup_that_starts_while_links_come_out_stops_the_reset() {
    let world = world_with(&whole_task(), "worktrees", &["5"]);
    add_folders(&world, "sessions", &["s"], DAY_MS);
    let folder = path_of("worktrees", "5");
    world
        .held_while_clearing
        .borrow_mut()
        .insert(folder.clone());
    let log = clean_to_do(&world);
    assert_eq!(
        log[log.len() - 2..],
        [cleared("5"), json!(["remove-folders"])]
    );
    assert!(world.disk.holds(&folder));
    // The session's row had gone by then, so its folder goes too.
    assert!(world.ids_left("sessions").is_empty());
    assert!(!world.disk.holds(&path_of("sessions", "s")));
    assert_eq!(world.tasks_left()[0]["worktree_path"], folder);
}

#[test]
fn a_task_is_read_again_once_it_is_locked() {
    let world = world_with(&whole_task(), "worktrees", &["5"]);
    let left_to_do =
        "UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role IS NULL LIMIT 1)";
    world.before_lock.replace(Some(left_to_do.to_owned()));
    assert_eq!(clean_to_do(&world), Vec::<Value>::new());
    assert_eq!(world.ids_left("sessions"), ["s"]);

    let world = world_with(&whole_task(), "worktrees", &["5"]);
    let deleted = "DELETE FROM sessions; DELETE FROM tasks";
    world.before_lock.replace(Some(deleted.to_owned()));
    assert_eq!(clean_to_do(&world), Vec::<Value>::new());

    // Another board's To Do is one too.
    let world = world_with(&whole_task(), "worktrees", &["5"]);
    let another_board = "INSERT INTO boards (id, name, position, is_home, created_at) VALUES ('bugs', 'Bugs', 1, 0, 't');
        INSERT INTO swimlanes (id, board_id, name, role, position, created_at) VALUES ('bugs-to-do', 'bugs', 'To Do', 'todo', 0, 't')";
    world.rows.execute(another_board);
    let moved = "UPDATE tasks SET swimlane_id = 'bugs-to-do'";
    world.before_lock.replace(Some(moved.to_owned()));
    assert!(clean_to_do(&world).contains(&json!(["kill", "s"])));

    // The session it has now is the one that ends.
    let world = World::with_rows(&whole_task());
    let restarted = "UPDATE tasks SET session_id = 'newer'";
    world.before_lock.replace(Some(restarted.to_owned()));
    let log = clean_to_do(&world);
    assert!(log.contains(&json!(["kill", "newer"])));
    assert!(!log.contains(&json!(["kill", "s"])));
}

#[test]
fn a_project_is_cleaned_in_order() {
    let run = "INSERT INTO automation_runs (id, automation_id, automation_name, type, task_id, swimlane_id, trigger, status, started_at) \
               SELECT 'cut-short', 'auto', 'Auto', 'send_message', 'done', id, 'enter', 'running', '2026-01-01T00:00:00.000Z' FROM swimlanes WHERE role = 'done'";
    let done = task(
        "done",
        ", archived_at, worktree_path",
        ", 't', '/repo/.kangentic/worktrees/9'",
    );
    let into_done = "UPDATE tasks SET swimlane_id = (SELECT id FROM swimlanes WHERE role = 'done') WHERE id = 'done'";
    let rows = [
        to_do("one", ", branch_name", ", 'b'"),
        done,
        into_done.to_owned(),
        run.to_owned(),
    ];
    let world = world_with(&rows, "sessions", &["kept", "old"]);
    world.is_stopping_enabled.set(true);
    world.removals.borrow_mut().insert(
        "done".to_owned(),
        crate::cleanup_world::RemovalAnswers {
            aside: json!(true),
            ..Default::default()
        },
    );
    let keep = HashSet::from(["kept".to_owned()]);
    let interrupted = wait_for(world.cleanup().clean(&owned(), &keep)).unwrap();
    assert_eq!(interrupted, 1);
    let steps: Vec<Value> = world
        .log
        .take()
        .iter()
        .map(|entry| entry[0].clone())
        .collect();
    let expected = [
        "distros",
        "reap",
        "git",
        "git",
        "git",
        "in-turn",
        "aside",
        "schedule-deletion",
        "delete",
        "purge-set-aside",
    ];
    assert_eq!(steps, expected);
    let uploads = PathBuf::from(PROJECT).join(".kangentic").join("uploads");
    assert_eq!(*world.uploads.asked.lock().unwrap(), [uploads]);
}
