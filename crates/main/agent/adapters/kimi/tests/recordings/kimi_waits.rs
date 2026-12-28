//! Waiting for a file of Kimi, on tokio's paused time. The cases are those of the original's
//! `kimi-session-history-parser.test.ts`.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_kimi::KimiAdapter;
use kangentic_agent_kimi::SessionIdSearch;
use tokio::time::{Instant, sleep};

use crate::computer::{Computer, LINUX, TokioClock};
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};

const INDEX: &str = "/home/dev/.kimi-code/session_index.jsonl";

fn listed(id: &str, work_dir: &str) -> String {
    format!("{{\"sessionId\":\"{id}\",\"sessionDir\":\"/s/{id}\",\"workDir\":\"{work_dir}\"}}\n")
}

/// Lists the sessions, each with a folder of its own that is as old as the launch.
fn list(disk: &FakeDisk, ids: &[&str], work_dir: &str) {
    disk.put(
        INDEX,
        ids.iter()
            .map(|id| listed(id, work_dir))
            .collect::<String>(),
    );
    for id in ids {
        disk.put_folder(&format!("/s/{id}"));
    }
}

fn search(cwd: &str) -> SessionIdSearch {
    SessionIdSearch {
        spawned_at_ms: RECORDED_AT_MS,
        cwd: cwd.to_owned(),
        cli_target: None,
        max_attempts: None,
        should_continue: None,
        claimed_session_ids: None,
    }
}

/// An adapter whose clock starts at the launch.
fn adapter() -> (KimiAdapter, Arc<FakeDisk>) {
    let computer = Computer::new(LINUX, FakeDisk::default()).at(TokioClock::from(RECORDED_AT_MS));
    (KimiAdapter::new(computer.services()), computer.disk)
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_session_until_its_first_message() {
    let (adapter, disk) = adapter();
    let started = Instant::now();
    let later = Arc::clone(&disk);
    tokio::spawn(async move {
        sleep(Duration::from_millis(120_500)).await;
        list(&later, &["a"], "/w");
    });
    let found = adapter.session_id_from_filesystem(&search("/w")).await;
    assert_eq!(found.as_deref(), Some("a"));
    // Once a second for a minute and a half, and then every 5 seconds.
    assert_eq!(started.elapsed(), Duration::from_secs(125));
}

#[tokio::test(start_paused = true)]
async fn gives_up_when_the_time_for_a_session_is_over() {
    let (adapter, disk) = adapter();
    disk.put(INDEX, listed("other", "/x"));
    let started = Instant::now();
    assert_eq!(
        adapter.session_id_from_filesystem(&search("/w")).await,
        None
    );
    let waited = started.elapsed();
    assert!(
        waited > Duration::from_secs(290) && waited <= Duration::from_secs(300),
        "{waited:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn stops_looking_when_the_session_is_over() {
    let (adapter, disk) = adapter();
    disk.put(INDEX, listed("other", "/x"));
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let search = SessionIdSearch {
        should_continue: Some(Arc::new(move || counted.fetch_add(1, Ordering::SeqCst) < 2)),
        ..search("/w")
    };
    let started = Instant::now();
    assert_eq!(adapter.session_id_from_filesystem(&search).await, None);
    assert_eq!(
        (asked.load(Ordering::SeqCst), started.elapsed()),
        (3, Duration::from_secs(3))
    );

    let twice = SessionIdSearch {
        max_attempts: Some(2),
        should_continue: None,
        ..search
    };
    let started = Instant::now();
    assert_eq!(adapter.session_id_from_filesystem(&twice).await, None);
    assert_eq!(started.elapsed(), Duration::from_secs(2));
}

#[tokio::test(start_paused = true)]
async fn leaves_a_session_to_the_launch_that_took_it() {
    let (adapter, disk) = adapter();
    list(&disk, &["first"], "/w");
    let claimed: Arc<Mutex<HashSet<String>>> =
        Arc::new(Mutex::new(HashSet::from(["first".to_owned()])));
    let read = Arc::clone(&claimed);
    let search = SessionIdSearch {
        claimed_session_ids: Some(Arc::new(move || read.lock().unwrap().clone())),
        ..search("/w")
    };
    let later = Arc::clone(&claimed);
    // The other launch gives it back while this one waits.
    tokio::spawn(async move {
        sleep(Duration::from_millis(2_500)).await;
        later.lock().unwrap().clear();
    });
    let started = Instant::now();
    let found = adapter.session_id_from_filesystem(&search).await;
    assert_eq!(
        (found.as_deref(), started.elapsed()),
        (Some("first"), Duration::from_secs(3))
    );
}

/// A folder may hold hundreds of old sessions, and only the last can be new.
#[tokio::test(start_paused = true)]
async fn looks_at_the_last_session_only() {
    let (adapter, disk) = adapter();
    list(&disk, &["a", "b", "c"], "/w");
    for id in ["a", "b", "c"] {
        disk.put_created(&format!("/s/{id}"), RECORDED_AT_MS - 60_000);
    }
    let search = SessionIdSearch {
        max_attempts: Some(3),
        ..search("/w")
    };
    assert_eq!(adapter.session_id_from_filesystem(&search).await, None);
    assert_eq!(disk.count("created"), 3);
}

/// Kimi writes down the real path of the folder it runs in.
#[tokio::test(start_paused = true)]
async fn finds_a_session_through_a_link() {
    let (adapter, disk) = adapter();
    disk.put_folder("/real/w");
    disk.put_link("/w", "/real/w");
    list(&disk, &["a"], "/real/w");
    let found = adapter.session_id_from_filesystem(&search("/w")).await;
    assert_eq!(found.as_deref(), Some("a"));
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_file_of_a_session() {
    let (adapter, disk) = adapter();
    let later = Arc::clone(&disk);
    tokio::spawn(async move {
        sleep(Duration::from_millis(1_200)).await;
        list(&later, &["a"], "/w");
        later.put("/s/a/agents/main/wire.jsonl", "");
    });
    let started = Instant::now();
    let found = adapter.home().locate("a", None).await;
    assert_eq!(found.as_deref(), Some("/s/a/agents/main/wire.jsonl"));
    assert_eq!(started.elapsed(), Duration::from_millis(1_500));
    let started = Instant::now();
    assert_eq!(adapter.home().locate("none", None).await, None);
    assert_eq!(started.elapsed(), Duration::from_secs(10));
}
