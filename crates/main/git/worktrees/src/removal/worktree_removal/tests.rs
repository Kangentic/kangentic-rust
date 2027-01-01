//! The cases of `tests/unit/remove-worktree.test.ts`, `worktree-removal-*.test.ts`, `move-worktree-aside.test.ts`
//! and the removals of `worktree-links.test.ts`. A reap is always a fake one, so no process is looked for.

use super::*;
use crate::disk::{DiskError, LinkKind, WorktreeDisk};
use crate::test_support::{
    FakeWorktrees, FaultyDisk, Log, Played, Programs, Repository, Said, ScriptedRemote, TempFolder,
    fake_worktrees, fake_worktrees_at_host_on, fake_worktrees_starting, git_in, make_link,
    system_error, task,
};
use kangentic_git_core::error::PlainError;
use kangentic_git_core::process::zombie_reaper::{ReapReason, StopTarget};
use kangentic_shared_types::LeftoverStopOutcome;
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

const TREE: &str = ".kangentic/worktrees/5";

/// A project with the worktree `5`, made by the real git.
struct Real {
    repository: Repository,
    disk: FaultyDisk,
    fake: FakeWorktrees,
    manager: WorktreeManager,
}

impl Real {
    async fn new() -> Self {
        let repository = Repository::new();
        repository.write(".gitignore", ".kangentic/\nnode_modules\ndatasets\n");
        repository.commit_file("first");
        repository.write("node_modules/package/index.js", "module");
        repository.write("datasets/big.bin", "data");
        repository.git(&["worktree", "add", "-q", TREE, "-b", "five"]);
        let disk = FaultyDisk::default();
        let fake = fake_worktrees(disk.clone());
        let manager = fake.worktrees.manager(&repository.path()).await.unwrap();
        Self {
            repository,
            disk,
            fake,
            manager,
        }
    }

    fn tree(&self) -> String {
        self.repository.at(TREE)
    }

    /// Links `node_modules` and `datasets` of the project into the worktree.
    async fn link(&self) {
        let (tree, project) = (self.tree(), self.repository.path());
        self.fake.worktrees.link_node_modules(&tree, &project).await;
        let folders = ["datasets".to_owned()];
        self.fake
            .worktrees
            .link_worktree_folders(&tree, &project, &folders)
            .await;
        assert!(
            self.repository
                .exists(&format!("{TREE}/node_modules/package/index.js"))
        );
        assert!(self.repository.exists(&format!("{TREE}/datasets/big.bin")));
    }

    /// Nothing of the project's own went with the worktree.
    fn assert_project_is_whole(&self) {
        for file in [
            "node_modules/package/index.js",
            "datasets/big.bin",
            "first.txt",
        ] {
            assert!(self.repository.exists(file), "{file} is gone");
        }
    }

    fn is_known_to_git(&self) -> bool {
        let list = self.repository.git(&["worktree", "list", "--porcelain"]);
        list.contains("branch refs/heads/five")
    }
}

/// A project whose git a test plays, so that time can be wound on.
struct Scripted {
    disk: FaultyDisk,
    fake: FakeWorktrees,
    remote: Arc<ScriptedRemote>,
    project: String,
    manager: WorktreeManager,
}

impl Scripted {
    /// Git refuses to remove a worktree, and does the rest.
    async fn new() -> Self {
        Self::playing(|line| {
            if line.contains("worktree remove") {
                Said::Refuses
            } else {
                Said::Prints(String::new())
            }
        })
        .await
    }

    async fn playing(answer: impl Fn(&str) -> Said + Send + Sync + 'static) -> Self {
        let remote = ScriptedRemote::playing(answer);
        let disk = FaultyDisk::default();
        let fake = fake_worktrees_at_host_on(&remote, disk.clone());
        let project = fake.host_folder("project");
        fake.host_folder(&format!("project/{TREE}/src"));
        let manager = fake.worktrees.manager(&project).await.unwrap();
        Self {
            disk,
            fake,
            remote,
            project,
            manager,
        }
    }

    fn tree(&self) -> String {
        Platform::current().join(&[&self.project, ".kangentic", "worktrees", "5"])
    }

    /// The folder of the worktree cannot go.
    fn hold(&self, code: &'static str) {
        self.disk.fail_always("rmdir", "5", code);
    }

    fn is_there(&self) -> bool {
        std::fs::symlink_metadata(self.tree()).is_ok()
    }

    async fn remove(&self, options: &WorktreeRemovalOptions) -> bool {
        self.manager
            .remove_worktree(&self.tree(), options)
            .await
            .unwrap()
    }
}

fn by(caller: WorktreeRemovalCaller, profile: WorktreeRemovalProfile) -> WorktreeRemovalOptions {
    WorktreeRemovalOptions {
        caller: Some(caller),
        profile,
        ..WorktreeRemovalOptions::default()
    }
}

fn fast() -> WorktreeRemovalOptions {
    by(WorktreeRemovalCaller::Cleanup, WorktreeRemovalProfile::Fast)
}

fn reaped() -> ReapedProcess {
    ReapedProcess {
        pid: 41,
        command_line: "node server.js".to_owned(),
        reason: ReapReason::WorktreeOrphan,
        started_at_ms: None,
    }
}

fn holder(from_kangentic: bool) -> WorktreeHolder {
    WorktreeHolder {
        pid: 42,
        image: "node.exe".to_owned(),
        command_line: "node server.js".to_owned(),
        from_kangentic,
    }
}

#[test]
fn only_a_folder_right_below_the_worktrees_is_ever_removed() {
    for (platform, project) in [
        (Platform::Windows, "C:\\dev\\app"),
        (Platform::Linux, "/dev/app"),
    ] {
        let at = |parts: &[&str]| {
            let parts: Vec<&str> = std::iter::once(project)
                .chain(parts.iter().copied())
                .collect();
            platform.join(&parts)
        };
        let check = |path: &str| assert_removable_worktree_path(platform, project, path);
        check(&at(&[".kangentic", "worktrees", "5"])).unwrap();
        let root = if platform.is_windows() { "C:\\" } else { "/" };
        let error = check(root).unwrap_err().to_string();
        assert_eq!(
            error,
            format!("Refusing to remove a filesystem root as a worktree: {root}")
        );
        let worktrees = at(&[".kangentic", "worktrees"]);
        let error = check(project).unwrap_err().to_string();
        assert_eq!(
            error,
            format!("Refusing to remove {project}: it is not a direct child of {worktrees}.")
        );
        for path in [
            worktrees.clone(),
            at(&[".kangentic"]),
            at(&[".kangentic", "worktrees", "5", "src"]),
            at(&[".kangentic", "worktrees", "5", "..", "..", ".."]),
            at(&["..", "other", ".kangentic", "worktrees", "5"]),
        ] {
            check(&path).unwrap_err();
        }
        // Kept from the original: a folder whose name begins with two dots counts as one outside.
        check(&at(&[".kangentic", "worktrees", "..odd"])).unwrap_err();
    }
    // The same folders on another drive.
    let other_drive = "D:\\dev\\app\\.kangentic\\worktrees\\5";
    assert_removable_worktree_path(Platform::Windows, "C:\\dev\\app", other_drive).unwrap_err();
}

#[test]
fn names_how_long_a_folder_stayed_and_what_would_not_go() {
    let buckets = [
        (0, "<1m"),
        (59_999, "<1m"),
        (60_000, "1-5m"),
        (299_999, "1-5m"),
        (300_000, "5-30m"),
        (1_799_999, "5-30m"),
        (1_800_000, "30m-2h"),
        (7_199_999, "30m-2h"),
        (7_200_000, "2h+"),
    ];
    for (milliseconds, bucket) in buckets {
        assert_eq!(stayed_for_bucket(milliseconds), bucket, "{milliseconds}");
    }
    assert_eq!(removal_syscall_of(None), "none");
    assert_eq!(removal_syscall_of(Some("rmdir")), "rmdir");
    assert_eq!(removal_syscall_of(Some("copyfile")), "other");
    let class = |path| removal_path_class_of(Platform::Linux, "/dev/app/5", path);
    assert_eq!(class(None), "none");
    for (path, expected) in [
        ("/dev/app/5", "root"),
        ("/dev/app/5/.git", ".git"),
        ("/dev/app/5/packages/web/node_modules/x", "node_modules"),
        ("/dev/app/5/src", "other"),
        ("/dev/app/6/node_modules", "other"),
    ] {
        assert_eq!(class(Some(path)), expected, "{path}");
    }
    let class = |path| removal_path_class_of(Platform::Windows, r"C:\dev\app\5", Some(path));
    for (path, expected) in [
        (r"c:\DEV\app\5", "root"),
        ("C:/dev/app/5/.git/index", ".git"),
        (r"C:\dev\app\5\web\node_modules\x", "node_modules"),
        (r"D:\dev\app\5", "other"),
        (r"C:\dev\app\5.old\.git", "other"),
    ] {
        assert_eq!(class(path), expected, "{path}");
    }
    assert_eq!(holder_tree_of(&[]), "none");
    assert_eq!(holder_tree_of(&[holder(false)]), "outside");
    assert_eq!(holder_tree_of(&[holder(false), holder(true)]), "kangentic");
}

/// Failures are counted under these words, over all versions of the app.
#[test]
fn each_caller_has_its_word() {
    use WorktreeRemovalCaller as Caller;
    let words = [
        (Caller::DoneFallback, "done_fallback"),
        (Caller::DoneRetryDelayed, "done_retry_delayed"),
        (Caller::DoneRetryFinal, "done_retry_final"),
        (Caller::DoneRetryStop, "done_retry_stop"),
        (Caller::DoneRetryRecheck, "done_retry_recheck"),
        (Caller::DoneRetryLateReap, "done_retry_late_reap"),
        (Caller::Cleanup, "cleanup"),
        (Caller::StaleCleanup, "stale_cleanup"),
        (Caller::StartupRetry, "startup_retry"),
        (Caller::McpDelete, "mcp_delete"),
        (Caller::ProjectDelete, "project_delete"),
        (Caller::Spare, "spare"),
        (Caller::CreateClear, "create_clear"),
        (Caller::default(), "other"),
    ];
    for (caller, word) in words {
        assert_eq!(caller.as_str(), word);
    }
}

#[tokio::test]
async fn git_removes_a_worktree_and_what_its_links_name_stays() {
    let real = Real::new().await;
    real.link().await;
    assert!(
        real.manager
            .remove_worktree(&real.tree(), &fast())
            .await
            .unwrap()
    );
    assert!(!real.repository.exists(TREE) && !real.is_known_to_git());
    real.assert_project_is_whole();
    assert!(
        real.fake.processes.calls().is_empty(),
        "a removal that works looks for no process"
    );
    // One that is gone counts as removed.
    assert!(
        real.manager
            .remove_worktree(&real.tree(), &fast())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_worktree_moves_aside_without_its_links_and_git_forgets_it() {
    let real = Real::new().await;
    real.link().await;
    let options = WorktreeRemovalOptions::default();
    assert!(
        real.manager
            .move_worktree_aside(&real.tree(), &options)
            .await
            .unwrap()
    );
    assert!(!real.repository.exists(TREE) && !real.is_known_to_git());
    let copies = real.repository.names_in(".kangentic/removed-worktrees");
    let [copy] = copies.as_slice() else {
        panic!("{copies:?}");
    };
    let kept = real
        .repository
        .names_in(&format!(".kangentic/removed-worktrees/{copy}"));
    assert_eq!(kept, [".gitignore", "first.txt"]);
    real.fake
        .worktrees
        .delete_removed_worktrees_now(&real.repository.path())
        .await;
    real.assert_project_is_whole();

    // The branch can have its worktree at the same path again.
    real.repository
        .git(&["worktree", "add", "-q", TREE, "five"]);
    assert!(real.repository.exists(&format!("{TREE}/first.txt")));
}

#[tokio::test]
async fn a_move_that_fails_changes_nothing_and_one_of_nothing_still_prunes() {
    let real = Real::new().await;
    real.link().await;
    let told = Arc::new(Mutex::new(0));
    let count = Arc::clone(&told);
    let listener: WorktreeListener = Arc::new(move |_path| {
        *count.lock().unwrap() += 1;
        Box::pin(async { Ok(()) })
    });
    real.fake
        .worktrees
        .set_worktree_removed_listener(Some(listener));
    real.disk.fail_always("rename", "5", "EBUSY");
    let options = WorktreeRemovalOptions::default();
    let move_aside = async || {
        real.manager
            .move_worktree_aside(&real.tree(), &options)
            .await
            .unwrap()
    };
    assert!(!move_aside().await);
    assert!(
        real.is_known_to_git()
            && real
                .repository
                .exists(&format!("{TREE}/node_modules/package"))
    );
    assert_eq!(*told.lock().unwrap(), 0);

    real.disk.heal();
    real.fake
        .worktrees
        .clear_worktree_links(&real.tree(), &RemoveWithRetryOptions::once())
        .await;
    std::fs::remove_dir_all(real.tree()).unwrap();
    assert!(move_aside().await);
    assert!(!real.is_known_to_git());
    assert_eq!(*told.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_path_a_creation_holds_is_only_the_holders_to_remove() {
    let real = Real::new().await;
    let hold = real
        .fake
        .worktrees
        .try_hold_worktree_creation(&real.tree())
        .unwrap();
    let others = fast();
    assert!(
        !real
            .manager
            .remove_worktree(&real.tree(), &others)
            .await
            .unwrap()
    );
    assert!(
        !real
            .manager
            .move_worktree_aside(&real.tree(), &others)
            .await
            .unwrap()
    );
    assert!(real.is_known_to_git() && real.repository.exists(TREE));
    assert!(real.fake.reports.all().is_empty());
    let own = WorktreeRemovalOptions {
        own_creation: true,
        ..fast()
    };
    assert!(
        real.manager
            .remove_worktree(&real.tree(), &own)
            .await
            .unwrap()
    );
    assert!(!real.is_known_to_git());
    assert!(
        real.fake
            .worktrees
            .is_worktree_creation_in_flight(&real.tree())
    );
    drop(hold);
}

#[tokio::test]
async fn a_link_that_will_not_come_out_stops_the_removal_before_anything_goes() {
    let real = Real::new().await;
    real.link().await;
    for call in ["unlink", "rmdir"] {
        real.disk.fail_always(call, "datasets", "EACCES");
    }
    assert!(
        !real
            .manager
            .remove_worktree(&real.tree(), &fast())
            .await
            .unwrap()
    );
    assert!(real.is_known_to_git() && real.repository.exists(&format!("{TREE}/first.txt")));
    real.assert_project_is_whole();
    let reports = real.fake.reports.all();
    assert!(
        reports.iter().any(|report| report.contains("refused=true")),
        "{reports:?}"
    );
}

/// Git would go through it into the packages of the project.
#[cfg(windows)]
#[tokio::test]
async fn git_is_never_asked_while_windows_will_not_say_what_node_modules_is() {
    let project = Scripted::playing(|_| Said::Prints(String::new())).await;
    let packages = project.fake.host_folder("project/node_modules/left-pad");
    let link = format!(r"{}\node_modules", project.tree());
    let modules = format!(r"{}\node_modules", project.project);
    kangentic_agent_common::files::SystemFiles
        .make_link(&modules, &link, LinkKind::Junction)
        .unwrap();
    project.disk.call_a_link_a_folder(true);
    project
        .disk
        .fail_always("readlink", "node_modules", "EPERM");
    assert!(!project.remove(&fast()).await);
    let asked = project.remote.asked();
    assert!(
        asked.iter().all(|line| !line.contains("worktree remove")),
        "{asked:?}"
    );
    assert!(project.is_there() && std::fs::symlink_metadata(&link).is_ok());
    assert!(std::fs::exists(&packages).unwrap());
    let reports = project.fake.reports.all();
    assert!(
        reports.iter().any(|report| report.contains("refused=true")),
        "{reports:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn what_git_refuses_is_removed_by_hand_and_pruned() {
    let project = Scripted::new().await;
    assert!(project.remove(&fast()).await);
    assert!(!project.is_there());
    let asked = project.remote.asked();
    let [.., remove, prune] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert!(
        remove.contains(&format!("worktree remove {} --force", project.tree())),
        "{remove}"
    );
    assert!(prune.contains("worktree prune"));
}

/// Kept from the original.
#[tokio::test(start_paused = true)]
async fn a_prune_that_fails_after_the_folder_is_gone_reads_as_a_failed_removal() {
    let project = Scripted::playing(|_| Said::Refuses).await;
    assert!(!project.remove(&fast()).await);
    assert!(!project.is_there());
}

#[tokio::test(start_paused = true)]
async fn a_folder_that_is_held_costs_no_more_than_its_profile_allows() {
    for (profile, least, limit, scan) in [
        (WorktreeRemovalProfile::Thorough, 29_000, 31_000, 5_000),
        (WorktreeRemovalProfile::Moderate, 500, 3_000, 5_000),
        (WorktreeRemovalProfile::Fast, 0, 10, 1_500),
    ] {
        let project = Scripted::new().await;
        project.hold("EBUSY");
        let started_at = Instant::now();
        assert!(
            !project
                .remove(&by(WorktreeRemovalCaller::Cleanup, profile))
                .await
        );
        let took = started_at.elapsed().as_millis();
        assert!((least..=limit).contains(&took), "{profile:?} took {took}ms");
        let looked = [format!("reap {scan}"), format!("holders {scan}")];
        assert_eq!(project.fake.processes.calls(), looked);
        assert_eq!(
            project.fake.processes.paths(),
            [project.tree(), project.tree()]
        );
        assert!(
            project
                .remote
                .asked()
                .last()
                .unwrap()
                .contains("worktree prune")
        );
        let timed_out = format!("timed_out={}", profile == WorktreeRemovalProfile::Thorough);
        assert!(project.fake.reports.all()[0].contains(&timed_out));
    }
}

#[tokio::test(start_paused = true)]
async fn node_modules_gets_at_most_ten_seconds_of_the_thirty() {
    let project = Scripted::new().await;
    std::fs::create_dir(Platform::current().join(&[&project.tree(), "node_modules"])).unwrap();
    project.disk.fail_always("rmdir", "node_modules", "EBUSY");
    let started_at = Instant::now();
    let deadline = WorktreeRemovalProfile::Thorough.deadline(THOROUGH_REMOVAL_BUDGET);
    let tree = project.tree();
    let worktrees = &project.fake.worktrees;
    let profile = WorktreeRemovalProfile::Thorough;
    assert!(
        worktrees
            .clear_links_and_node_modules(&tree, profile, deadline)
            .await
    );
    let took = started_at.elapsed();
    assert!(
        took > Duration::from_secs(8) && took < Duration::from_millis(10_500),
        "{took:?}"
    );

    let deadline = Some(Instant::now() + Duration::from_secs(4));
    let half = node_modules_deadline(deadline).unwrap() - Instant::now();
    assert_eq!(half, Duration::from_secs(2));
    assert_eq!(node_modules_deadline(None), None);
    assert_eq!(
        git_timeout_within(GIT_REMOVAL_TIMEOUT, deadline),
        Duration::from_secs(4)
    );
    assert_eq!(
        git_timeout_within(GIT_REMOVAL_TIMEOUT, Some(Instant::now())),
        Duration::from_secs(1)
    );
    assert_eq!(
        git_timeout_within(GIT_REMOVAL_TIMEOUT, None),
        GIT_REMOVAL_TIMEOUT
    );
}

#[tokio::test(start_paused = true)]
async fn tries_once_more_when_a_reap_ended_something() {
    let project = Scripted::new().await;
    project.hold("EBUSY");
    let disk = project.disk.clone();
    project
        .fake
        .processes
        .reaps(vec![reaped()], move || disk.heal());
    assert!(project.remove(&fast()).await);
    assert!(!project.is_there());
    assert!(project.fake.reports.all().is_empty());
    assert_eq!(project.fake.processes.calls(), ["reap 1500"]);

    // The second round of a thorough removal has 10 seconds.
    let project = Scripted::new().await;
    project.hold("EBUSY");
    project.fake.processes.reaps(vec![reaped()], || {});
    let started_at = Instant::now();
    assert!(!project.remove(&WorktreeRemovalOptions::default()).await);
    let took = started_at.elapsed();
    assert!(
        took > Duration::from_secs(30) && took < Duration::from_secs(42),
        "{took:?}"
    );
    assert!(project.fake.reports.all()[0].contains("reaped=some"));
}

#[tokio::test(start_paused = true)]
async fn reports_what_would_not_go_who_asked_and_who_holds_it() {
    let project = Scripted::new().await;
    project.hold("EPERM");
    project.fake.processes.hold(vec![holder(true)]);
    let options = WorktreeRemovalOptions {
        stayed_for_ms: Some(400_000),
        ..by(
            WorktreeRemovalCaller::DoneRetryFinal,
            WorktreeRemovalProfile::Fast,
        )
    };
    assert!(!project.remove(&options).await);
    let reports = project.fake.reports.all();
    let [report] = reports.as_slice() else {
        panic!("{reports:?}");
    };
    let platform = Platform::current();
    for part in [
        "source=worktree_removal",
        "error_name=WorktreeRemovalFailedError",
        "errno=EPERM",
        "profile=fast",
        "timed_out=false",
        "holders=some",
        "holder_tree=kangentic",
        "refused=false",
        "caller=done_retry_final",
        "path_class=root",
        " syscall=rmdir",
        "reaped=none blocked_by=no_delete stayed_for=5-30m",
        &format!("platform={}", platform.as_str()),
    ] {
        assert!(report.contains(part), "{part} is not in {report}");
    }
    assert!(report.ends_with(" warning"), "nobody sees this one fail");

    let options = WorktreeRemovalOptions {
        stayed_for_ms: Some(400_000),
        ..fast()
    };
    assert!(!project.remove(&options).await);
    let reports = project.fake.reports.all();
    let report = reports.last().unwrap();
    assert!(
        report.contains("caller=cleanup") && report.ends_with(" error"),
        "{report}"
    );
    assert!(
        !report.contains("stayed_for"),
        "only the last try of a Done move says it"
    );
    assert!(project.fake.counted.all().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_failure_the_reap_explains_is_counted_and_not_reported() {
    let project = Scripted::new().await;
    project.hold("EPERM");
    let options = WorktreeRemovalOptions {
        reap_left_running: true,
        ..fast()
    };
    assert!(!project.remove(&options).await);
    assert!(project.fake.reports.all().is_empty());
    let platform = Platform::current();
    let counted = format!(
        "app_error source=worktree_removal message=A worktree the reap left a process in could not be removed \
         reason=reap_left_running caller=cleanup profile=fast errno=EPERM platform={}",
        platform.as_str()
    );
    assert_eq!(project.fake.counted.all(), [counted]);
}

/// Windows says `EBUSY` for a folder some program works in, which no look at command lines finds.
#[tokio::test(start_paused = true)]
async fn a_busy_folder_nobody_holds_is_counted_while_another_try_follows() {
    let is_windows = Platform::current().is_windows();
    let fast = WorktreeRemovalProfile::Fast;
    for (caller, holders, is_counted) in [
        (WorktreeRemovalCaller::DoneFallback, Vec::new(), is_windows),
        (
            WorktreeRemovalCaller::DoneRetryDelayed,
            Vec::new(),
            is_windows,
        ),
        (WorktreeRemovalCaller::StartupRetry, Vec::new(), is_windows),
        (WorktreeRemovalCaller::DoneRetryFinal, Vec::new(), false),
        // The rest of the delete tries this folder again, and reports as an error what stays then.
        (WorktreeRemovalCaller::ProjectDelete, Vec::new(), false),
        (
            WorktreeRemovalCaller::DoneFallback,
            vec![holder(false)],
            false,
        ),
    ] {
        let project = Scripted::new().await;
        project.hold("EBUSY");
        project.fake.processes.hold(holders);
        assert!(!project.remove(&by(caller, fast)).await);
        let counted = project.fake.counted.all();
        assert_eq!(counted.len(), usize::from(is_counted), "{caller:?}");
        let reports = project.fake.reports.all();
        assert_eq!(reports.len(), usize::from(!is_counted), "{caller:?}");
        assert!(
            reports
                .iter()
                .all(|report| report.contains(" blocked_by=held") && report.ends_with(" warning"))
        );
        assert!(
            counted
                .iter()
                .all(|line| line.contains("reason=no_holder_seen"))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_listeners_hear_of_a_removal_and_cannot_stop_it() {
    let listener =
        |work: fn() -> BoxFuture<'static, Result<(), Cause>>| -> Option<WorktreeListener> {
            Some(Arc::new(move |_path| work()))
        };
    let failing = || listener(|| Box::pin(async { Err(Arc::new(PlainError::new("no")) as Cause) }));

    let project = Scripted::new().await;
    let worktrees = &project.fake.worktrees;
    worktrees.set_worktree_removing_listener(failing());
    worktrees.set_worktree_removed_listener(failing());
    assert!(project.remove(&fast()).await);
    let reports = project.fake.reports.all();
    let stages = ["removing_listener", "removed_listener"];
    assert_eq!(
        reports,
        stages.map(|stage| { format!("stage={stage} source=git_worktree error_name=Error error") })
    );

    // One that hangs has two seconds.
    let project = Scripted::new().await;
    let hanging = listener(|| Box::pin(std::future::pending()));
    project
        .fake
        .worktrees
        .set_worktree_removing_listener(hanging);
    let started_at = Instant::now();
    assert!(project.remove(&fast()).await);
    let took = started_at.elapsed().as_millis();
    assert!((2_000..2_100).contains(&took), "{took}ms");
}

#[tokio::test(start_paused = true)]
async fn the_first_listener_goes_before_everything_and_the_last_only_after_success() {
    let project = Scripted::new().await;
    let told = Arc::new(Mutex::new(Vec::new()));
    let listener = |word: &'static str| -> Option<WorktreeListener> {
        let (told, disk) = (Arc::clone(&told), project.disk.clone());
        Some(Arc::new(move |path: String| {
            told.lock()
                .unwrap()
                .push((word, path, disk.calls("rmdir").len()));
            Box::pin(async { Ok(()) })
        }))
    };
    project
        .fake
        .worktrees
        .set_worktree_removing_listener(listener("removing"));
    project
        .fake
        .worktrees
        .set_worktree_removed_listener(listener("removed"));
    let words = || -> Vec<&'static str> {
        let told = std::mem::take(&mut *told.lock().unwrap());
        assert!(told.iter().all(|(_, path, _)| *path == project.tree()));
        told.iter().map(|(word, ..)| *word).collect()
    };
    project.hold("EPERM");
    assert!(!project.remove(&fast()).await);
    assert_eq!(told.lock().unwrap()[0].2, 0, "nothing was removed yet");
    assert_eq!(words(), ["removing"]);
    project.disk.heal();
    std::fs::remove_dir_all(project.tree()).unwrap();
    assert!(project.remove(&fast()).await);
    assert_eq!(
        words(),
        ["removing", "removed"],
        "one that is gone too, for a watcher may still be there"
    );
}

#[tokio::test]
async fn a_removal_stops_the_setup_and_waits_for_the_creation() {
    let real = Real::new().await;
    real.link().await;
    let worktrees = &real.fake.worktrees;
    let hold = worktrees.try_hold_worktree_creation(&real.tree()).unwrap();
    let (own, other) = (CancellationToken::new(), CancellationToken::new());
    let _setup = worktrees.register_background_setup(&real.tree(), own.clone());
    let elsewhere = real.repository.at(".kangentic/worktrees/6");
    let _other_setup = worktrees.register_background_setup(&elsewhere, other.clone());
    // The creation ends once its script was stopped.
    let is_over = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ends = Arc::clone(&is_over);
    let creation = tokio::spawn(async move {
        own.cancelled().await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        ends.store(true, std::sync::atomic::Ordering::SeqCst);
        drop(hold);
    });
    worktrees
        .prepare_worktree_for_removal(&real.tree(), WorktreeRemovalProfile::Thorough, None)
        .await;
    assert!(is_over.load(std::sync::atomic::Ordering::SeqCst));
    creation.await.unwrap();
    assert!(!other.is_cancelled());
    assert!(!real.repository.exists(&format!("{TREE}/node_modules")));
    assert!(!real.repository.exists(&format!("{TREE}/datasets")));
    real.assert_project_is_whole();
    assert!(
        real.manager
            .remove_worktree(&real.tree(), &fast())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn clears_the_big_part_of_a_tasks_own_leftover_and_of_nothing_else() {
    let real = Real::new().await;
    let worktrees = &real.fake.worktrees;
    let phases = Mutex::new(Vec::new());
    let on_progress = |phase: &str| phases.lock().unwrap().push(phase.to_owned());
    let project = real.repository.path();
    let prepare = async |task: &Task, project: &str, is_on: bool| {
        worktrees
            .prepare_stale_worktree_for_creation(task, project, is_on, Some(&on_progress))
            .await
    };
    let modules = format!("{TREE}/node_modules");
    let leave_modules = || {
        real.repository.write(&format!("{modules}/x/index.js"), "x");
    };
    leave_modules();
    assert!(!prepare(&task(6), &project, true).await, "nothing is there");
    assert!(
        !prepare(&task(5), &project, false).await,
        "worktrees are off"
    );
    let mut has_one = task(5);
    has_one.worktree_path = Some(real.tree());
    assert!(
        !prepare(&has_one, &project, true).await,
        "the worktree is the task's, and lives"
    );
    let nested = real.tree();
    std::fs::create_dir_all(Platform::current().join(&[&nested, ".kangentic", "worktrees", "5"]))
        .unwrap();
    assert!(
        !prepare(&task(5), &nested, true).await,
        "the project is a worktree itself"
    );
    let plain = TempFolder::new();
    plain.make_folder(TREE);
    assert!(
        !prepare(&task(5), &plain.path(), true).await,
        "there is no git"
    );
    assert!(real.repository.exists(&modules) && phases.lock().unwrap().is_empty());

    assert!(prepare(&task(5), &project, true).await);
    assert!(!real.repository.exists(&modules));
    assert_eq!(*phases.lock().unwrap(), ["creating-worktree"]);

    // A mark that names another task keeps everything.
    leave_modules();
    let git_folder = git_in(&real.tree(), &["rev-parse", "--absolute-git-dir"]);
    std::fs::write(
        format!("{}/kangentic-task", git_folder.trim()),
        "another-task\n",
    )
    .unwrap();
    assert!(!prepare(&task(5), &project, true).await);
    assert!(real.repository.exists(&modules));
}

#[tokio::test]
async fn a_folder_link_git_never_knew_stays_whole_too() {
    let real = Real::new().await;
    real.repository.write("shared/file.txt", "kept");
    make_link(
        &real.repository,
        "shared",
        &format!("{TREE}/lib/shared"),
        LinkKind::Junction,
    );
    let plain = by(WorktreeRemovalCaller::Cleanup, WorktreeRemovalProfile::Fast);
    // Git leaves the link to this app when it is told that it cannot remove the folder.
    std::fs::remove_file(real.repository.at(&format!("{TREE}/.git"))).unwrap();
    assert!(
        real.manager
            .remove_worktree(&real.tree(), &plain)
            .await
            .unwrap()
    );
    assert!(!real.repository.exists(TREE));
    assert!(real.repository.exists("shared/file.txt"));
}

/// Kept from 0.74.0: only the links that were written down are taken out, so git meets one that was made by hand.
/// Whether git goes into a junction depends on its version. The app's own delete never does.
#[tokio::test(start_paused = true)]
async fn a_link_made_by_hand_is_still_there_when_git_is_asked() {
    let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
    let noted = Arc::clone(&seen);
    let project = Scripted::playing(move |line| {
        let Some((_, tree)) = line.split_once("worktree remove ") else {
            return Said::Prints(String::new());
        };
        let tree = std::path::Path::new(tree.trim_end_matches(" --force"));
        let is_there = tree.join("lib/shared/file.txt").exists();
        noted.lock().unwrap().push(is_there);
        Said::Refuses
    })
    .await;
    // Git's own folder of the worktree has no list of links.
    let git_folder = project.fake.host_folder("project/.git/worktrees/5");
    let platform = Platform::current();
    let git_file = platform.join(&[&project.tree(), ".git"]);
    std::fs::write(git_file, format!("gitdir: {git_folder}\n")).unwrap();
    let shared = project.fake.host_folder("project/shared");
    let kept = platform.join(&[&shared, "file.txt"]);
    std::fs::write(&kept, "kept").unwrap();
    let library = platform.join(&[&project.tree(), "lib"]);
    std::fs::create_dir(&library).unwrap();
    let link = platform.join(&[&library, "shared"]);
    project
        .disk
        .make_link(&shared, &link, LinkKind::Junction)
        .unwrap();

    assert!(project.remove(&fast()).await);
    assert_eq!(*seen.lock().unwrap(), [true]);
    assert!(!project.is_there());
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "kept");
}

/// The check is what stands between a wrong path and the owner's own folder.
#[tokio::test]
async fn neither_way_to_remove_touches_anything_but_a_worktree() {
    let real = Real::new().await;
    real.link().await;
    real.fake
        .worktrees
        .set_worktree_removing_listener(Some(Arc::new(|path| {
            panic!("{path} was about to be removed");
        })));
    let changes = || ["unlink", "rmdir", "rename"].map(|call| real.disk.calls(call));
    let before = changes();
    let own = WorktreeRemovalOptions {
        own_creation: true,
        ..fast()
    };
    for path in [
        String::new(),
        ".kangentic/worktrees".to_owned(),
        format!("{TREE}/src"),
        format!("{TREE}/../../.."),
        "node_modules".to_owned(),
    ] {
        let path = real.repository.at(&path);
        real.manager.remove_worktree(&path, &own).await.unwrap_err();
        real.manager
            .move_worktree_aside(&path, &own)
            .await
            .unwrap_err();
    }
    assert_eq!(changes(), before);
    real.assert_project_is_whole();
    assert!(real.is_known_to_git() && real.repository.exists(&format!("{TREE}/first.txt")));
}

#[tokio::test(start_paused = true)]
async fn a_prune_that_fails_after_a_move_is_not_the_moves_failure() {
    let project = Scripted::playing(|_| Said::Refuses).await;
    let options = WorktreeRemovalOptions {
        timeout: Some(Duration::from_secs(3)),
        ..WorktreeRemovalOptions::default()
    };
    let tree = project.tree();
    let moved = project.manager.move_worktree_aside(&tree, &options);
    assert!(moved.await.unwrap());
    assert!(!project.is_there());
    assert!(
        project
            .remote
            .asked()
            .last()
            .unwrap()
            .contains("worktree prune")
    );
    assert_eq!(
        project.remote.timeouts().last(),
        Some(&Some(Duration::from_secs(3)))
    );
}

/// The second round fails for another reason.
#[tokio::test(start_paused = true)]
async fn a_report_has_the_error_of_the_last_round_and_the_time_of_both() {
    let project = Scripted::new().await;
    project.hold("EBUSY");
    let disk = project.disk.clone();
    project.fake.processes.reaps(vec![reaped()], move || {
        disk.heal();
        disk.fail_always("rmdir", "5", "ENOSPC");
    });
    assert!(!project.remove(&WorktreeRemovalOptions::default()).await);
    let reports = project.fake.reports.all();
    let report = &reports[0];
    assert!(
        report.contains("errno=ENOSPC") && report.contains("timed_out=true"),
        "{report}"
    );
}

/// The folder goes at once in the second round, and only git's note of it stays.
#[tokio::test(start_paused = true)]
async fn a_report_says_that_the_first_round_had_no_time_left_when_the_second_had() {
    for is_held_at_first in [true, false] {
        let project = Scripted::playing(|line| {
            let refused = ["worktree remove", "worktree prune"];
            if refused.iter().any(|command| line.contains(command)) {
                Said::Refuses
            } else {
                Said::Prints(String::new())
            }
        })
        .await;
        if is_held_at_first {
            project.hold("EBUSY");
        }
        let disk = project.disk.clone();
        let heal = move || disk.heal();
        project.fake.processes.reaps(vec![reaped()], heal);
        assert!(!project.remove(&WorktreeRemovalOptions::default()).await);
        let reports = project.fake.reports.all();
        let expected = format!("timed_out={is_held_at_first}");
        assert!(reports[0].contains(&expected), "{}", reports[0]);
    }
}

/// Only a refusal of a folder itself is one nobody can explain.
#[tokio::test(start_paused = true)]
async fn a_busy_folder_inside_is_counted_and_a_busy_file_is_reported() {
    let is_windows = Platform::current().is_windows();
    for (call, name, is_counted) in [("rmdir", "src", is_windows), ("unlink", "a.txt", false)] {
        let project = Scripted::new().await;
        let file = Platform::current().join(&[&project.tree(), "src", "a.txt"]);
        std::fs::write(file, "a").unwrap();
        project.disk.fail_always(call, name, "EBUSY");
        let options = by(
            WorktreeRemovalCaller::DoneFallback,
            WorktreeRemovalProfile::Fast,
        );
        assert!(!project.remove(&options).await);
        assert_eq!(
            project.fake.counted.all().len(),
            usize::from(is_counted),
            "{call}"
        );
        assert_eq!(
            project.fake.reports.all().len(),
            usize::from(!is_counted),
            "{call}"
        );
    }
}

/// What somebody reads who looks for the reason that a folder stayed.
#[tokio::test(start_paused = true)]
async fn the_log_has_each_step_and_who_holds_the_folder() {
    let project = Scripted::new().await;
    let tree = project.tree();
    let log = Log::listen();
    assert!(project.remove(&fast()).await);
    let lines = log.take();
    let git_failed =
        "INFO [WORKTREE] remove step=git-remove failed in 0ms, falling back to manual removal: ";
    assert_eq!(
        lines[..2],
        [
            format!("INFO [WORKTREE] remove start: {tree} (profile=fast)"),
            "INFO [WORKTREE] remove step=node-modules done in 0ms".to_owned(),
        ]
    );
    assert!(lines[2].starts_with(git_failed), "{lines:?}");
    assert_eq!(
        lines[3..],
        [
            "INFO [WORKTREE] remove step=manual-rm done in 0ms".to_owned(),
            format!("INFO [WORKTREE] remove finished: {tree} removed=true total=0ms"),
        ]
    );

    let project = Scripted::new().await;
    let tree = project.tree();
    project.hold("EPERM");
    let long = WorktreeHolder {
        command_line: format!("node {}", "x".repeat(300)),
        ..holder(true)
    };
    project.fake.processes.reaps(vec![reaped()], || {});
    project.fake.processes.hold(vec![holder(false), long]);
    log.take();
    assert!(!project.remove(&fast()).await);
    let lines = log.take();
    let has = |line: &str| assert!(lines.iter().any(|one| one == line), "{line}: {lines:#?}");
    has("INFO [WORKTREE] remove step=reap done in 0ms (killed=1)");
    let errno = DiskError::new(&system_error("EPERM"), "rmdir", &tree).errno;
    has(&format!(
        "WARN [WorktreeManager] Could not remove worktree after retries: {tree} (code=EPERM errno={errno} \
         syscall=rmdir path={tree}): EPERM: operation not permitted, rmdir '{tree}'"
    ));
    // 200 characters of a command line, "node " among them.
    has(&format!(
        "WARN [WORKTREE] remove finished: {tree} removed=false timedOut=false total=0ms holders=2 \
         pid=42 tree=outside cmd=node server.js | pid=42 tree=kangentic cmd=node {}",
        "x".repeat(195)
    ));

    let project = Scripted::new().await;
    let tree = project.tree();
    project.hold("EBUSY");
    log.take();
    let options = WorktreeRemovalOptions {
        reap_left_running: true,
        ..WorktreeRemovalOptions::default()
    };
    assert!(!project.remove(&options).await);
    let lines = log.take();
    let has = |line: &str| assert!(lines.iter().any(|one| one == line), "{line}: {lines:#?}");
    has(&format!(
        "WARN [WORKTREE] remove step=manual-rm timed out after 0ms (budget 0ms): {tree}"
    ));
    has(&format!(
        "WARN [WORKTREE] remove finished: {tree} removed=false timedOut=true total=0ms holders=none"
    ));
    has(
        "INFO [WORKTREE] Counting but not reporting a removal failure (reap_left_running): caller=other errno=EBUSY",
    );
}

/// Without git there is no error of the disk, so the report has the code of the start that failed.
#[tokio::test]
async fn a_git_that_is_gone_is_named_as_what_failed() {
    let project = Scripted::playing(|_| Said::Down("the host is away")).await;
    let log = Log::listen();
    assert!(!project.remove(&fast()).await);
    let lines = log.take();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("(code=unknown errno=? syscall=? path=?): ")),
        "{lines:#?}"
    );

    let real = Real::new().await;
    // The folder stays too, so the last try to prune is what failed.
    let programs = Programs::without(|_| true);
    let nowhere = fake_worktrees_starting(programs, Platform::current(), FaultyDisk::default());
    let manager = nowhere
        .worktrees
        .manager(&real.repository.path())
        .await
        .unwrap();
    assert!(
        !manager
            .remove_worktree(&real.tree(), &fast())
            .await
            .unwrap()
    );
    let report = &nowhere.reports.all()[0];
    for part in ["errno=ENOENT", "path_class=none", " syscall=none"] {
        assert!(report.contains(part), "{part} is not in {report}");
    }
    let errno = if cfg!(windows) { -4058 } else { -2 };
    let line = format!(
        "WARN [WorktreeManager] Could not remove worktree after retries: {} (code=ENOENT errno={errno} \
         syscall=? path=?): spawn git ENOENT",
        real.tree()
    );
    log.assert_has(&line);
}

/// It is only reported.
#[tokio::test]
async fn a_listener_that_panics_does_not_stop_the_removal() {
    let real = Real::new().await;
    real.fake
        .worktrees
        .set_worktree_removing_listener(Some(Arc::new(|_| {
            Box::pin(async { panic!("the listener is broken") })
        })));
    let (tree, options) = (real.tree(), fast());
    let removed = real.manager.remove_worktree(&tree, &options);
    assert!(removed.await.unwrap());
    assert!(!real.repository.exists(TREE));
    let reports = real.fake.reports.all();
    assert!(
        reports.len() == 1 && reports[0].starts_with("stage=removing_listener "),
        "{reports:?}"
    );
}

#[tokio::test]
async fn what_holds_a_removal_up_is_in_the_log() {
    let real = Real::new().await;
    let (tree, worktrees) = (real.tree(), &real.fake.worktrees);
    let log = Log::listen();
    let hold = worktrees.try_hold_worktree_creation(&tree).unwrap();
    assert!(!real.manager.remove_worktree(&tree, &fast()).await.unwrap());
    assert!(
        !real
            .manager
            .move_worktree_aside(&tree, &fast())
            .await
            .unwrap()
    );
    assert_eq!(
        log.take(),
        ["remove", "move aside"].map(|what| format!(
            "WARN [WORKTREE] {what} skipped: {tree} (a creation is still setting it up)"
        ))
    );
    let stop = CancellationToken::new();
    let _setup = worktrees.register_background_setup(&tree, stop.clone());
    let creation = tokio::spawn(async move {
        stop.cancelled().await;
        drop(hold);
    });
    let profile = WorktreeRemovalProfile::Fast;
    worktrees
        .prepare_worktree_for_removal(&tree, profile, None)
        .await;
    creation.await.unwrap();
    let lines = log.take();
    assert_eq!(
        lines[..2],
        [
            format!(
                "INFO [WORKTREE] remove step=setup-stop: stopped the setup script still running in {tree}"
            ),
            format!("INFO [WORKTREE] remove step=creation-wait done in 0ms: {tree}"),
        ]
    );
    let options = fast();
    let moved = real.manager.move_worktree_aside(&tree, &options);
    assert!(moved.await.unwrap());
    let copy = real.repository.names_in(".kangentic/removed-worktrees");
    let copy = real
        .repository
        .at(&format!(".kangentic/removed-worktrees/{}", copy[0]));
    log.assert_has(&format!(
        "INFO [WORKTREE] moved aside: {tree} -> {copy} in 0ms"
    ));
}

/// The reaper of the app, over a list of processes that are none. No program is started, and none is ended.
#[tokio::test]
async fn the_apps_reaper_finds_and_ends_what_is_in_the_worktree_and_nothing_beside_it() {
    let row = |pid: u32, command: &str| {
        serde_json::json!({
            "ProcessId": pid,
            "ParentProcessId": 1,
            "CommandLine": command,
            "CreationDate": "/Date(1700000000000)/",
        })
    };
    let rows = serde_json::json!([
        row(4_000_001, r"node C:\work\.kangentic\worktrees\5\server.js"),
        row(4_000_002, r"node C:\work\.kangentic\worktrees\55\server.js"),
        row(4_000_003, r"node C:\work\server.js"),
    ]);
    let programs = Programs::playing(move |command| {
        assert!(command.starts_with("powershell "), "{command}");
        Some(Played::Prints(rows.to_string()))
    });
    let fake = fake_worktrees_starting(programs, Platform::Windows, FaultyDisk::default());
    let reaper = ZombieReaper::new(fake.worktrees.git(), 1);
    let stopped = Arc::new(Mutex::new(Vec::new()));
    let stops = Arc::clone(&stopped);
    reaper.set_identity_tree_stop(Some(Arc::new(move |target: StopTarget| {
        stops
            .lock()
            .unwrap()
            .push((target.pid, target.started_at_ms));
        Box::pin(async { Ok(LeftoverStopOutcome::Stopped) })
    })));
    let processes: &dyn WorktreeProcesses = &reaper;
    let tree = r"C:\work\.kangentic\worktrees\5";
    let timeout = Duration::from_secs(5);

    let holders = processes.holders(tree, timeout).await;
    let pids: Vec<u32> = holders.iter().map(|holder| holder.pid).collect();
    assert_eq!(pids, [4_000_001]);
    assert!(stopped.lock().unwrap().is_empty(), "looking ends nothing");

    let reaped = processes.reap(tree, timeout).await;
    let pids: Vec<u32> = reaped.iter().map(|process| process.pid).collect();
    assert_eq!(pids, [4_000_001]);
    assert_eq!(*stopped.lock().unwrap(), [(4_000_001, 1_700_000_000_000)]);
}

/// Nobody sets it up and it is gone already, so there is nothing to stop, to wait for or to clear.
#[tokio::test]
async fn getting_a_folder_ready_that_is_gone_does_nothing() {
    let real = Real::new().await;
    let gone = real.repository.at(".kangentic/worktrees/gone");
    let log = Log::listen();
    let worktrees = &real.fake.worktrees;
    worktrees
        .prepare_worktree_for_removal(&gone, WorktreeRemovalProfile::Thorough, None)
        .await;
    assert_eq!(log.take(), [""; 0]);
    assert!(real.repository.exists(TREE));
    real.assert_project_is_whole();
}
