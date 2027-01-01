//! The lock on `.claude.json`. Not recorded, because the original waits with timers. The cases are those of
//! `claude-json-lock.test.ts`.

use std::io::ErrorKind;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_claude::claude::launch::claude_json_lock::*;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use tokio::time::{Instant, sleep};

use crate::Computer;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::outside::Warnings;

const HOUR_MS: i64 = 60 * 60 * 1000;

struct Locked {
    computer: Computer,
    lock: ClaudeJsonLock,
    path: String,
}

fn on(platform: Platform) -> Locked {
    let computer = Computer::with(FakeDisk::default(), platform);
    computer.disk.put_folder(&computer.machine.home);
    Locked {
        lock: ClaudeJsonLock::new(computer.machine.clone()),
        path: claude_json_lock_path(&computer.machine, None),
        computer,
    }
}

impl Locked {
    /// Somebody else holds it, and touched it this long after now.
    fn held(self, touched_after_ms: i64) -> Self {
        let disk = &self.computer.disk;
        disk.put_folder_at(&self.path, RECORDED_AT_MS + touched_after_ms);
        self
    }

    fn is_there(&self) -> bool {
        self.computer.disk.exists(&self.path)
    }
}

#[tokio::test(start_paused = true)]
async fn holds_the_folder_while_the_work_runs() {
    let locked = on(Platform::Linux);
    let answer = locked
        .lock
        .with_lock(None, async { locked.is_there() })
        .await;
    assert!(answer.unwrap());
    assert!(!locked.is_there());
    // Work that fails gives it back too.
    let failed: Result<(), &str> = locked
        .lock
        .with_lock(None, async { Err("no") })
        .await
        .unwrap();
    assert_eq!(failed, Err("no"));
    assert!(!locked.is_there());
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_live_holder() {
    let locked = on(Platform::Linux).held(0);
    let started_at = Instant::now();
    let release = async {
        sleep(Duration::from_millis(60)).await;
        locked.computer.disk.remove_tree(&locked.path).unwrap();
    };
    let work = locked.lock.with_lock(None, async { started_at.elapsed() });
    let (ran_after, ()) = tokio::join!(work, release);
    // The tries come after 50 and after another 100 ms.
    assert_eq!(ran_after.unwrap().as_millis(), 150);
    assert!(!locked.is_there());
}

#[tokio::test(start_paused = true)]
async fn takes_a_lock_that_was_left_behind_at_once() {
    let locked = on(Platform::Linux).held(-CLAUDE_JSON_LOCK_STALE_MS - 1);
    let started_at = Instant::now();
    locked.lock.with_lock(None, async {}).await.unwrap();
    assert_eq!(started_at.elapsed(), Duration::ZERO);
    assert!(!locked.is_there());
}

#[tokio::test(start_paused = true)]
async fn writers_go_one_after_the_other() {
    let locked = on(Platform::Linux);
    locked.computer.disk.put_folder("/accounts/2");
    let timeline = Arc::new(Mutex::new(Vec::new()));
    let work = |name: &'static str| {
        let timeline = Arc::clone(&timeline);
        async move {
            timeline.lock().unwrap().push(format!("{name} starts"));
            sleep(Duration::from_millis(5)).await;
            timeline.lock().unwrap().push(format!("{name} ends"));
        }
    };
    // The file of an account waits in the same line.
    let (first, second, third) = tokio::join!(
        locked.lock.with_lock(None, work("a")),
        locked
            .lock
            .with_file_lock("/accounts/2/.claude.json", work("b")),
        locked.lock.with_lock(None, work("c")),
    );
    first.and(second).and(third).unwrap();
    let expected = [
        "a starts", "a ends", "b starts", "b ends", "c starts", "c ends",
    ];
    assert_eq!(*timeline.lock().unwrap(), expected);
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_holder_that_stays() {
    let locked = on(Platform::Linux).held(HOUR_MS);
    let started_at = Instant::now();
    let mut ran = false;
    let failed = locked.lock.with_lock(None, async { ran = true }).await;
    let failed = failed.unwrap_err();
    assert!(failed.is_timeout());
    let text = format!("Lock file is already being held: {}", locked.path);
    assert_eq!(failed.to_string(), text);
    assert!(!ran);
    assert!(started_at.elapsed() >= CLAUDE_JSON_LOCK_BUDGET);
    assert!(started_at.elapsed() < CLAUDE_JSON_LOCK_BUDGET + Duration::from_secs(1));
    assert!(locked.is_there());
}

#[tokio::test(start_paused = true)]
async fn waits_while_windows_removes_the_folder() {
    let locked = on(Platform::Windows);
    let disk = &locked.computer.disk;
    disk.fail_times("mkdir", &locked.path, ErrorKind::PermissionDenied, 1);
    locked.lock.with_lock(None, async {}).await.unwrap();
    assert_eq!(disk.count("mkdir"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_refusal_that_stays_is_named_and_the_folder_is_not_touched() {
    // Old enough that whoever looked at it would remove it.
    let locked = on(Platform::Windows).held(-HOUR_MS);
    let disk = &locked.computer.disk;
    disk.fail("mkdir", &locked.path, ErrorKind::PermissionDenied);
    let failed = locked.lock.with_lock(None, async {}).await.unwrap_err();
    assert!(failed.is_timeout());
    let text = format!(
        "Lock file could not be taken (mkdir refused: EPERM): {}",
        locked.path
    );
    assert_eq!(failed.to_string(), text);
    assert!(std::error::Error::source(&failed).is_some());
    assert!(locked.is_there());
}

#[tokio::test(start_paused = true)]
async fn the_last_try_decides_what_is_said() {
    let locked = on(Platform::Windows).held(HOUR_MS);
    let disk = &locked.computer.disk;
    disk.fail_times("mkdir", &locked.path, ErrorKind::PermissionDenied, 1);
    let failed = locked.lock.with_lock(None, async {}).await.unwrap_err();
    assert!(matches!(failed, ClaudeJsonLockError::Held { .. }));
    assert!(locked.is_there());
}

#[tokio::test(start_paused = true)]
async fn any_other_failure_is_returned_at_once() {
    for (platform, kind) in [
        (Platform::Linux, ErrorKind::PermissionDenied),
        (Platform::MacOs, ErrorKind::PermissionDenied),
        (Platform::Linux, ErrorKind::NotFound),
        (Platform::Windows, ErrorKind::StorageFull),
    ] {
        let locked = on(platform);
        locked.computer.disk.fail("mkdir", &locked.path, kind);
        let started_at = Instant::now();
        let failed = locked.lock.with_lock(None, async {}).await.unwrap_err();
        assert!(!failed.is_timeout());
        assert!(matches!(failed, ClaudeJsonLockError::Disk(error) if error.kind() == kind));
        assert_eq!(started_at.elapsed(), Duration::ZERO);
    }
}

#[tokio::test(start_paused = true)]
async fn a_writer_that_stops_waiting_leaves_no_lock() {
    let locked = on(Platform::Linux);
    let work = locked.lock.with_lock(None, sleep(Duration::from_secs(60)));
    assert!(
        tokio::time::timeout(Duration::from_secs(1), work)
            .await
            .is_err()
    );
    assert!(!locked.is_there());
}

/// The original holds a lock for stale only when it is older than ten seconds.
#[tokio::test(start_paused = true)]
async fn a_lock_of_ten_seconds_still_counts() {
    let locked = on(Platform::Linux).held(-CLAUDE_JSON_LOCK_STALE_MS);
    let failed = locked.lock.with_lock(None, async {}).await.unwrap_err();
    assert!(matches!(failed, ClaudeJsonLockError::Held { .. }));
    assert!(locked.is_there());
}

#[tokio::test(start_paused = true)]
async fn a_stale_lock_that_cannot_be_removed_is_held() {
    let locked = on(Platform::Linux).held(-HOUR_MS);
    let disk = &locked.computer.disk;
    disk.fail("remove", &locked.path, ErrorKind::PermissionDenied);
    let failed = locked.lock.with_lock(None, async {}).await.unwrap_err();
    assert!(matches!(failed, ClaudeJsonLockError::Held { .. }));
    assert!(locked.is_there());
}

/// `rmSync` takes a plain file as well as a folder.
#[tokio::test(start_paused = true)]
async fn takes_a_stale_lock_that_is_a_plain_file() {
    let locked = on(Platform::Linux);
    let disk = &locked.computer.disk;
    disk.put_at(&locked.path, "", RECORDED_AT_MS - HOUR_MS, 1);
    locked.lock.with_lock(None, async {}).await.unwrap();
    assert!(!locked.is_there());
}

/// The work is done, so a lock that cannot be taken away is only said in the log.
#[tokio::test(start_paused = true)]
async fn says_when_the_lock_cannot_be_taken_away() {
    let warnings = Warnings::listen();
    let locked = on(Platform::Linux);
    let work = async {
        let disk = &locked.computer.disk;
        disk.fail("remove", &locked.path, ErrorKind::PermissionDenied);
    };
    locked.lock.with_lock(None, work).await.unwrap();
    // The lock is given back on a thread for the disk.
    let start = format!("[CLAUDE_JSON_LOCK] Could not release {}: ", locked.path);
    assert!(warnings.any_thread_said(&start));
}
