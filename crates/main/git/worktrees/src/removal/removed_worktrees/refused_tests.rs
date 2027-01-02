//! A copy that access is refused to: when the user hears of it, and what macOS needs before such a copy goes.

use std::sync::mpsc;

use super::*;
use crate::disk::LinkKind;
use crate::test_support::{
    FakeWorktrees, FaultyDisk, Played, Programs, TempFolder, fake_worktrees_since, make_link,
};

const ASIDE: &str = ".kangentic/removed-worktrees";

/// When the run of the app began. Only a name with a real time in it is one of this run.
const BEGAN_AT: i64 = EARLIEST_ASIDE_TIME_MS + 1_000_000;

/// How long a test waits for the second look, which is over by then.
const PAST_SECOND_LOOK_MS: i64 = 32_000;

/// Each word of a command, as one line, and what it does.
type Plays = Box<dyn Fn(&str) -> Option<Played> + Send + Sync>;

struct Project {
    folder: TempFolder,
    disk: FaultyDisk,
    fake: FakeWorktrees,
    /// The programs that were started.
    ran: Arc<Mutex<Vec<String>>>,
    told: Arc<Mutex<Vec<ProjectFolderLeft>>>,
}

impl Project {
    /// `clears` answers the command that takes the access rules off.
    fn on(platform: Platform, disk: FaultyDisk, clears: Plays) -> Self {
        let folder = TempFolder::new();
        folder.write("live/kept.txt", "kept");
        let ran = Arc::<Mutex<Vec<String>>>::default();
        let started = Arc::clone(&ran);
        let programs = Programs::playing(move |command| {
            lock(&started).push(command.to_owned());
            clears(command)
        });
        let fake = fake_worktrees_since(BEGAN_AT, programs, platform, disk.clone());
        let told = Arc::<Mutex<Vec<ProjectFolderLeft>>>::default();
        let hears = Arc::clone(&told);
        let listener: FolderLeftListener = Arc::new(move |left| lock(&hears).push(left));
        fake.worktrees
            .set_removed_worktree_left_listener(Some(listener));
        Self {
            folder,
            disk,
            fake,
            ran,
            told,
        }
    }

    fn new() -> Self {
        let none = Box::new(|_: &str| Some(Played::Gone));
        Self::on(Platform::current(), FaultyDisk::default(), none)
    }

    /// Sets a copy aside that has three files and a folder `out/locked`. Its name.
    fn set_aside(&self, number: u32, aside_at: i64) -> String {
        let name = format!("{number}-{}-0a1b2c", in_base_36(aside_at));
        for file in ["0.txt", "1.txt", "2.txt", "out/locked/inner.txt"] {
            self.folder.write(&format!("{ASIDE}/{name}/{file}"), "x");
        }
        name
    }

    /// One copy of this run, whose folder `locked` nobody may look at.
    fn refused() -> (Self, String) {
        let project = Self::new();
        let copy = project.set_aside(42, BEGAN_AT);
        project.refuse("locked");
        (project, copy)
    }

    /// Nobody may look at what has this name.
    fn refuse(&self, name: &str) {
        // Windows asks whether it is a link before it lists it.
        let (call, code) = match cfg!(windows) {
            true => ("readlink", "EPERM"),
            false => ("scandir", "EACCES"),
        };
        self.disk.fail_always(call, name, code);
    }

    fn schedule(&self) {
        let worktrees = &self.fake.worktrees;
        worktrees.schedule_removed_worktree_deletion(&self.folder.path());
    }

    fn drain(&self) -> Option<Arc<Drain>> {
        let worktrees = &self.fake.worktrees;
        let key = path_key(worktrees.platform(), &self.folder.path());
        let drains = lock(&worktrees.drains().running);
        drains.by_project.get(&key).cloned()
    }

    async fn idle(&self) {
        while let Some(drain) = self.drain() {
            drain.done.cancelled().await;
        }
    }

    /// As the project opens.
    async fn open(&self) {
        self.schedule();
        self.idle().await;
    }

    async fn pass(&self, milliseconds: i64) {
        self.fake.clock.advance(milliseconds);
        sleep(Duration::from_millis(milliseconds.unsigned_abs())).await;
        self.idle().await;
    }

    async fn pass_the_wait(&self) {
        self.pass(PAST_SECOND_LOOK_MS).await;
    }

    /// The copies that were told of, each with the entry that kept it.
    fn told(&self) -> Vec<(String, Option<String>)> {
        let told = lock(&self.told).clone();
        assert!(told.iter().all(|left| left.reported));
        told.into_iter()
            .map(|left| (left.path, left.blocked_path))
            .collect()
    }

    fn path(&self, copy: &str, entry: &str) -> String {
        let platform = self.fake.worktrees.platform();
        let root = removed_worktrees_root_for(&self.folder.path(), platform);
        let parts = [root.as_str(), copy].into_iter().chain(entry.split('/'));
        platform.join(&parts.filter(|part| !part.is_empty()).collect::<Vec<_>>())
    }

    fn told_of(&self, copy: &str, entry: &str) -> (String, Option<String>) {
        (self.path(copy, ""), Some(self.path(copy, entry)))
    }

    fn has(&self, copy: &str) -> bool {
        self.folder.exists(&format!("{ASIDE}/{copy}"))
    }

    /// How often the folder of the copies was listed.
    fn looks(&self) -> usize {
        let lists = self.disk.calls("scandir");
        let is_root = |path: &&String| path.ends_with("removed-worktrees");
        lists.iter().filter(is_root).count()
    }

    /// The report of one copy that stays.
    fn assert_reported_once(&self, blocked_by: &str) {
        let reports = self.fake.reports.all();
        assert_eq!(reports.len(), 1, "{reports:?}");
        for part in [
            format!("blocked_by={blocked_by} "),
            "stage=removed_drain ".to_owned(),
            "source=git_worktree ".to_owned(),
        ] {
            assert!(reports[0].contains(&part), "{part} {reports:?}");
        }
        assert!(reports[0].ends_with(" error"), "a toast shows it");
    }

    fn assert_nobody_heard(&self) {
        assert_eq!(self.told(), []);
        assert!(self.fake.reports.all().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn tells_of_a_refused_copy_once_after_a_second_look() {
    let (project, copy) = Project::refused();
    project.open().await;
    project.assert_nobody_heard();
    project.pass_the_wait().await;
    assert_eq!(project.told(), [project.told_of(&copy, "out/locked")]);
    project.assert_reported_once("no_access");
    // Each later open of the project tries again, and says nothing.
    project.open().await;
    project.pass_the_wait().await;
    assert_eq!(project.told().len(), 1);
    project.assert_reported_once("no_access");
}

#[tokio::test(start_paused = true)]
async fn says_nothing_when_the_refusal_ends_before_the_second_look() {
    let (project, copy) = Project::refused();
    project.open().await;
    project.disk.heal();
    project.pass_the_wait().await;
    assert!(!project.has(&copy));
    project.assert_nobody_heard();
}

/// A held folder is let go of some time, a broken disk is no matter of rights, and of an earlier run's copy the user has
/// heard, or was not to hear.
#[tokio::test(start_paused = true)]
async fn says_nothing_of_a_copy_that_is_held_or_failed_otherwise_or_is_old() {
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;
    for (code, age) in [("EBUSY", 0), ("ENAMETOOLONG", 0), ("EPERM", DAY_MS)] {
        let project = Project::new();
        let copy = project.set_aside(42, BEGAN_AT - age);
        project.disk.fail_always("unlink", "1.txt", code);
        project.open().await;
        let looks = project.looks();
        project.pass_the_wait().await;
        assert_eq!(project.looks(), looks, "{code}: nobody looks again");
        project.open().await;
        assert!(project.has(&copy));
        project.assert_nobody_heard();
    }
}

/// What a name says of its time decides, and a folder of another name has none.
#[tokio::test(start_paused = true)]
async fn says_nothing_of_a_copy_whose_name_has_no_time() {
    let project = Project::new();
    project.folder.write(&format!("{ASIDE}/other/1.txt"), "x");
    project.disk.fail_always("unlink", "1.txt", "EPERM");
    project.open().await;
    project.pass_the_wait().await;
    assert!(project.has("other"));
    project.assert_nobody_heard();
}

#[tokio::test(start_paused = true)]
async fn looks_again_at_a_copy_that_a_delete_still_running_failed_on() {
    let (project, _) = Project::refused();
    project.folder.write(&format!("{ASIDE}/z-slow/0.txt"), "x");
    // The next copy waits for a script, and the delete with it.
    let script = Arc::new(Mutex::new(None));
    let (slot, worktrees) = (Arc::clone(&script), project.fake.worktrees.clone());
    project.disk.on("lstat", "z-slow", move || {
        *lock(&slot) = Some(worktrees.running_scripts().start());
    });
    project.schedule();
    let drain = project.drain().unwrap();
    while lock(&drain.progress).phase != Phase::WaitingForInitScript {
        sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(lock(&drain.progress).failed.len(), 1);
    project.fake.clock.advance(PAST_SECOND_LOOK_MS);
    sleep(Duration::from_millis(PAST_SECOND_LOOK_MS.unsigned_abs())).await;
    assert_eq!(project.told(), []);
    drop(lock(&script).take());
    project.idle().await;
    assert_eq!(project.told().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_stop_calls_the_second_look_off() {
    let (project, copy) = Project::refused();
    project.open().await;
    let worktrees = &project.fake.worktrees;
    worktrees
        .stop_removed_worktree_deletion(&project.folder.path())
        .await;
    let looks = project.looks();
    project.pass_the_wait().await;
    assert_eq!(project.looks(), looks);
    assert!(project.has(&copy));
    project.assert_nobody_heard();
}

#[tokio::test(start_paused = true)]
async fn no_second_look_comes_while_the_app_ends() {
    let (project, _) = Project::refused();
    project.open().await;
    let looks = project.looks();
    project.fake.reports.set_shutting_down(true);
    project.pass_the_wait().await;
    assert_eq!(project.looks(), looks);
    project.assert_nobody_heard();
}

#[tokio::test(start_paused = true)]
async fn plans_no_second_look_when_a_stop_comes_while_the_delete_fails() {
    let (project, _) = Project::refused();
    let (reached, mut arrives) = tokio::sync::mpsc::unbounded_channel();
    let (release, released) = mpsc::channel::<()>();
    // Alone in the last batch, so no later batch sees the stop.
    let call = if cfg!(windows) { "readlink" } else { "scandir" };
    project.disk.on(call, "locked", move || {
        reached.send(()).unwrap();
        released.recv().unwrap();
    });
    project.schedule();
    arrives.recv().await.unwrap();
    let folder = project.folder.path();
    let stops = project
        .fake
        .worktrees
        .stop_removed_worktree_deletion(&folder);
    let ((), ()) = tokio::join!(stops, async { release.send(()).unwrap() });
    let looks = project.looks();
    project.pass_the_wait().await;
    assert_eq!(project.looks(), looks);
    project.assert_nobody_heard();
}

#[tokio::test(start_paused = true)]
async fn names_the_refused_entry_and_not_the_held_one_before_it() {
    let (project, copy) = Project::refused();
    project.disk.fail_always("unlink", "0.txt", "EBUSY");
    project.open().await;
    project.pass_the_wait().await;
    assert_eq!(project.told(), [project.told_of(&copy, "out/locked")]);
}

#[tokio::test(start_paused = true)]
async fn a_second_refusal_inside_the_wait_moves_the_second_look_no_further() {
    let (project, _) = Project::refused();
    project.open().await;
    project.pass(20_000).await;
    project.open().await;
    project.assert_nobody_heard();
    // Past the look that was planned first, and well before one that the second refusal would plan.
    project.pass(PAST_SECOND_LOOK_MS - 20_000).await;
    assert_eq!(project.told().len(), 1);
    let looks = project.looks();
    project.pass_the_wait().await;
    assert_eq!(project.looks(), looks, "there was only one");
}

#[tokio::test(start_paused = true)]
async fn tells_of_a_second_copy_that_is_refused_while_the_first_one_waits() {
    let (project, copy) = Project::refused();
    project.open().await;
    project.pass(20_000).await;
    let later = project.set_aside(43, BEGAN_AT + 20_000);
    project.open().await;
    // The first one's second look comes while the later one is still inside its own wait.
    project.pass(12_000).await;
    let first = project.told_of(&copy, "out/locked");
    assert_eq!(project.told(), std::slice::from_ref(&first));
    project.pass_the_wait().await;
    let second = project.told_of(&later, "out/locked");
    assert_eq!(project.told(), [first, second]);
}

#[tokio::test(start_paused = true)]
async fn the_wait_starts_over_for_another_entry() {
    let (project, copy) = Project::refused();
    let name = format!("{ASIDE}/{copy}/zzz/shut/inner.txt");
    project.folder.write(&name, "x");
    project.refuse("shut");
    project.open().await;
    project.disk.allow("locked");
    project.pass_the_wait().await;
    project.assert_nobody_heard();
    project.pass_the_wait().await;
    assert_eq!(project.told(), [project.told_of(&copy, "zzz/shut")]);
}

#[tokio::test(start_paused = true)]
async fn tells_of_a_file_that_can_be_read_and_not_deleted() {
    let project = Project::new();
    let copy = project.set_aside(42, BEGAN_AT);
    project.disk.fail_always("unlink", "1.txt", "EPERM");
    project.disk.skip("chmod");
    project.open().await;
    project.pass_the_wait().await;
    assert_eq!(project.told(), [project.told_of(&copy, "1.txt")]);
    project.assert_reported_once("no_delete");
}

/// The other calls for the same work, as a phone's upload or a project's folder, and nobody to tell.
#[tokio::test(start_paused = true)]
async fn reports_a_refused_copy_without_anybody_to_tell() {
    let (project, _) = Project::refused();
    let worktrees = &project.fake.worktrees;
    worktrees.set_removed_worktree_left_listener(None);
    project.open().await;
    project.pass_the_wait().await;
    assert_eq!(project.told(), []);
    project.assert_reported_once("no_access");
}

/// A copy on macOS whose folder `locked` has a rule that denies to delete it, beside a link that leads out of the copy.
/// `clears` says what the command does, which hears the disk.
fn protected(
    platform: Platform,
    code: &'static str,
    clears: impl Fn(&FaultyDisk) -> Played + Send + Sync + 'static,
) -> (Project, String) {
    let disk = FaultyDisk::default();
    let of_command = disk.clone();
    let clears = Box::new(move |_: &str| Some(clears(&of_command)));
    let project = Project::on(platform, disk, clears);
    let copy = format!("42-{}-0a1b2c", in_base_36(BEGAN_AT));
    for file in ["0.txt", "1.txt", "node_modules/2.txt"] {
        let name = format!("{ASIDE}/{copy}/{file}");
        project.folder.write(&name, "x");
    }
    let locked = format!("{ASIDE}/{copy}/node_modules/locked");
    project.folder.make_folder(&locked);
    let link = format!("{ASIDE}/{copy}/node_modules/link");
    make_link(&project.folder, "live", &link, LinkKind::Junction);
    project.disk.fail_always("rmdir", "locked", code);
    project.disk.skip("chmod");
    (project, copy)
}

fn clears_it(disk: &FaultyDisk) -> Played {
    disk.allow("locked");
    Played::Prints(String::new())
}

/// The link and the files have gone by then, so the command meets only the refused folder and the one around it.
#[tokio::test(start_paused = true)]
async fn clears_the_access_rules_of_what_is_left_once_and_the_copy_goes() {
    let left = Arc::<Mutex<Vec<String>>>::default();
    let notes = Arc::clone(&left);
    let (project, copy) = protected(Platform::MacOs, "EACCES", move |disk| {
        let gone = ["unlink", "rmdir"].map(|call| disk.calls(call)).concat();
        *lock(&notes) = gone;
        clears_it(disk)
    });
    project.open().await;
    project.pass_the_wait().await;
    assert!(!project.has(&copy));
    let path = project.path(&copy, "");
    assert_eq!(
        *lock(&project.ran),
        [format!(
            "/usr/bin/find -x {path} ( -type d -o -type f -links 1 ) -exec /bin/chmod -h -N {{}} +"
        )]
    );
    let gone = lock(&left).clone();
    for entry in ["0.txt", "1.txt", "node_modules/2.txt", "node_modules/link"] {
        assert!(gone.contains(&project.path(&copy, entry)), "{entry}");
    }
    let link = project.path(&copy, "node_modules/link");
    assert!(!project.disk.calls("scandir").contains(&link));
    assert!(project.folder.exists("live/kept.txt"));
    project.assert_nobody_heard();
}

/// The delete ends with the error of the first entry that is refused, and a rule may lie on a later one.
#[tokio::test(start_paused = true)]
async fn clears_them_when_another_entry_was_refused_first() {
    let (project, copy) = protected(Platform::MacOs, "EACCES", clears_it);
    project.disk.fail_always("unlink", "0.txt", "EPERM");
    project.open().await;
    assert_eq!(lock(&project.ran).len(), 1);
    let left = project.folder.names_in(&format!("{ASIDE}/{copy}"));
    assert_eq!(left, ["0.txt"]);
}

#[tokio::test(start_paused = true)]
async fn clears_them_when_only_the_folder_of_the_copy_is_refused() {
    let (project, copy) = protected(Platform::MacOs, "EACCES", |disk| {
        disk.heal();
        Played::Prints(String::new())
    });
    project.disk.allow("locked");
    project.disk.fail_always("rmdir", "-0a1b2c", "EACCES");
    project.open().await;
    assert_eq!(lock(&project.ran).len(), 1);
    assert!(!project.has(&copy));
    project.assert_nobody_heard();
}

#[tokio::test(start_paused = true)]
async fn a_project_that_goes_clears_them_too() {
    let (project, copy) = protected(Platform::MacOs, "EACCES", clears_it);
    let (worktrees, folder) = (&project.fake.worktrees, project.folder.path());
    assert!(!worktrees.delete_removed_worktrees_now(&folder).await);
    assert!(!project.has(&copy));
    assert_eq!(lock(&project.ran).len(), 1);
    project.assert_nobody_heard();
}

#[tokio::test(start_paused = true)]
async fn tells_once_of_a_folder_that_stays_though_the_rules_were_cleared_or_would_not_go() {
    for (is_cleared, blocked_by) in [(true, "no_delete_cleared"), (false, "no_delete")] {
        let (project, copy) = protected(Platform::MacOs, "EACCES", move |_| match is_cleared {
            true => Played::Prints(String::new()),
            false => Played::Refuses(1, "no"),
        });
        project.open().await;
        assert_eq!(lock(&project.ran).len(), 1);
        // The walk, and the one after the command.
        let path = project.path(&copy, "");
        let lists = project.disk.calls("scandir");
        assert_eq!(lists.iter().filter(|list| **list == path).count(), 2);
        project.pass_the_wait().await;
        assert_eq!(lock(&project.ran).len(), 2, "one for each pass");
        let told = project.told_of(&copy, "node_modules/locked");
        assert_eq!(project.told(), [told]);
        project.assert_reported_once(blocked_by);
    }
}

#[tokio::test(start_paused = true)]
async fn runs_nothing_when_the_app_ends_before_the_rules_are_cleared() {
    let (project, copy) = protected(Platform::MacOs, "EACCES", clears_it);
    let reports = Arc::clone(&project.fake.reports);
    project
        .disk
        .on("rmdir", "locked", move || reports.set_shutting_down(true));
    project.open().await;
    assert!(lock(&project.ran).is_empty());
    assert!(project.has(&copy));
    project.assert_nobody_heard();
}

/// `EPERM` is the answer to a mark that no command takes off, and no other system has such rules.
#[tokio::test(start_paused = true)]
async fn runs_nothing_on_another_system_or_for_another_refusal() {
    for (platform, code) in [
        (Platform::Linux, "EACCES"),
        (Platform::MacOs, "EPERM"),
        #[cfg(windows)]
        (Platform::Windows, "EACCES"),
    ] {
        let (project, copy) = protected(platform, code, clears_it);
        project.open().await;
        assert!(project.has(&copy));
        assert!(lock(&project.ran).is_empty(), "{platform:?} {code}");
    }
}

/// Its other callers delete folders that Kangentic did not set aside.
#[tokio::test(start_paused = true)]
async fn the_delete_of_a_tree_alone_never_clears_them() {
    let (project, copy) = protected(Platform::MacOs, "EACCES", clears_it);
    let (path, watch) = (project.path(&copy, ""), While(|| true));
    let worktrees = &project.fake.worktrees;
    let deleted = worktrees.delete_tree_without_following_links(&path, &watch);
    assert_eq!(deleted.await.unwrap_err().code(), "EACCES");
    assert!(lock(&project.ran).is_empty());
}
