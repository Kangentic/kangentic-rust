//! A search on another thread, with the session it asks about on this one.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use kangentic_activity_tracking::{SessionIdCaptureSource, SystemClock, Timers};
use kangentic_agent_bridge::folder_scan::{ScanFolder, scan_with};
use kangentic_pty_lifecycle::Platform;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::lifecycle::session_id_manager::{
    FolderScan, FolderScanDone, SessionIdCaptureOutcome, SessionIdHost, SessionIdManager,
    SessionIdStart, SessionIdStrategy,
};
use tokio::task::LocalSet;

#[derive(Default)]
pub struct Sessions(pub RefCell<Vec<String>>);

impl SessionIdHost for Sessions {
    fn has_agent_session_id(&self, _: &str) -> bool {
        false
    }

    fn notify_agent_session_id(
        &self,
        session_id: &str,
        agent_session_id: &str,
        _: SessionIdCaptureSource,
    ) {
        let told = format!("{session_id} is {agent_session_id}");
        self.0.borrow_mut().push(told);
    }

    fn session_exists(&self, _: &str) -> bool {
        true
    }

    fn agent_session_id_of(&self, _: &str) -> Option<String> {
        None
    }

    fn claimed_session_ids_besides(&self, _: &str) -> HashSet<String> {
        HashSet::from(["taken".to_owned()])
    }

    fn typed_line_ran_at(&self, _: &str) -> Option<f64> {
        None
    }

    fn may_have_been_prompted(&self, _: &str) -> bool {
        true
    }

    fn on_capture_window_passed(&self, _: &str) {}

    fn on_capture_outcome(&self, _: &str, _: SessionIdCaptureOutcome) {}
}

struct Agent(ScanFolder);

impl AgentParser for Agent {
    fn session_id(&self) -> Option<&dyn SessionIdStrategy> {
        Some(self)
    }
}

impl SessionIdStrategy for Agent {
    fn scans_folder(&self) -> bool {
        true
    }

    fn scan_folder(&self, scan: FolderScan, done: FolderScanDone) {
        (self.0)(scan, done);
    }
}

pub fn start(sessions: &Rc<Sessions>, agent: &dyn AgentParser, cwd: &str) -> Rc<SessionIdManager> {
    let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
    let manager = SessionIdManager::new(timers, sessions.clone(), Platform::current());
    manager.init(SessionIdStart {
        session_id: "one",
        agent_parser: Some(agent),
        cwd,
        agent_name: "an-agent",
        has_known_agent_session_id: false,
        cli_target: None,
        started_at_ms: None,
    });
    manager
}

// runs-here: the search is a closure of this test, and nothing starts.
#[tokio::test]
async fn a_search_hears_of_its_session_from_the_thread_of_the_sessions() {
    let sessions = Rc::<Sessions>::default();
    LocalSet::new()
        .run_until(async {
            let agent = Agent(scan_with(|search| {
                Box::pin(async move {
                    let claimed = search.asks.claimed_session_ids();
                    let wanted = search.asks.should_continue();
                    // From a third thread, as a search that reads many files does.
                    let free = tokio::task::spawn_blocking(move || {
                        let claimed = claimed();
                        ["taken", "free"]
                            .into_iter()
                            .find(|id| !claimed.contains(*id))
                    });
                    let free = free.await.ok().flatten().filter(|_| wanted());
                    free.map(str::to_owned)
                })
            }));
            let _manager = start(&sessions, &agent, "project");
            let told = async {
                while sessions.0.borrow().is_empty() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            let in_time = tokio::time::timeout(Duration::from_secs(10), told).await;
            assert!(in_time.is_ok(), "the search did not end");
        })
        .await;
    assert_eq!(*sessions.0.borrow(), ["one is free"]);
}

/// The threads of a runtime that ends are waited for, so a search that went on would hold up the quit.
// runs-here: the search is a closure of this test, and nothing starts.
#[test]
fn a_search_ends_with_the_sessions() {
    let sessions = Rc::<Sessions>::default();
    let (began, has_begun) = mpsc::channel();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        unreachable!("the runtime of a test starts");
    };
    LocalSet::new().block_on(&runtime, async {
        let agent = Agent(scan_with(move |search| {
            let began = began.clone();
            Box::pin(async move {
                let _ = began.send(());
                tokio::time::sleep(Duration::from_secs(600)).await;
                drop(search);
                None
            })
        }));
        let _manager = start(&sessions, &agent, "project");
        while has_begun.try_recv().is_err() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let (ended, has_ended) = mpsc::channel();
    std::thread::spawn(move || {
        drop(runtime);
        let _ = ended.send(());
    });
    assert!(has_ended.recv_timeout(Duration::from_secs(10)).is_ok());
}
