//! What the core does by itself: watching, fetching, searching, looking for agents. All of it begins once the board
//! can be used, so none of it makes the start longer. How to add one: `.claude/rules/rust-start.md`.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;
use tokio::task::AbortHandle;

use super::desk::DeskThread;
use crate::marks::mark;

/// A window that never shows its board does not keep the services from starting for longer than this.
const PATIENCE: Duration = Duration::from_secs(5);

pub struct Service {
    /// For the log.
    pub name: &'static str,
    /// Starts it and returns at once. It runs in a task or on a thread of its own.
    pub start: fn(&DeskThread),
}

/// Every service, in the order they start.
pub const SERVICES: &[Service] = &[];

/// Starts the services once, when somebody says that the board can be used. They do not start after this is dropped.
pub struct AfterTheBoard {
    can_be_used: Arc<Notify>,
    waiting: AbortHandle,
}

impl AfterTheBoard {
    pub fn start(services: &'static [Service], desk: DeskThread) -> Self {
        let can_be_used = Arc::new(Notify::new());
        let told = Arc::clone(&can_be_used);
        let waiting = tokio::spawn(async move {
            if tokio::time::timeout(PATIENCE, told.notified()).await.is_err() {
                eprintln!("[start] no window has said that its board can be used, so the services start now");
            }
            mark("core-services-start");
            for service in services {
                println!("[start] {}", service.name);
                (service.start)(&desk);
            }
        });
        Self {
            can_be_used,
            waiting: waiting.abort_handle(),
        }
    }

    /// Later calls change nothing.
    pub fn board_can_be_used(&self) {
        self.can_be_used.notify_one();
    }
}

impl Drop for AfterTheBoard {
    fn drop(&mut self) {
        self.waiting.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::start_list::CORE_WORK;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};

    use kangentic_run_guard::RunGuard;
    use tokio::runtime::Handle;

    /// A desk, whose databases are open. The folder goes when it is dropped.
    fn desk() -> (DeskThread, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        (DeskThread::start(&guard, Handle::current()).unwrap(), folder)
    }

    async fn let_others_run() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_service_starts_when_the_board_can_be_used_and_only_once() {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        const COUNTS: &[Service] = &[Service {
            name: "counts",
            start: |_| {
                STARTED.fetch_add(1, Ordering::Relaxed);
            },
        }];
        let (desk, _folder) = desk();
        let services = AfterTheBoard::start(COUNTS, desk.clone());
        let_others_run().await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 0);
        services.board_can_be_used();
        services.board_can_be_used();
        let_others_run().await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 1);
        desk.finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_board_that_never_shows_does_not_hold_the_services_for_ever() {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        const COUNTS: &[Service] = &[Service {
            name: "counts",
            start: |_| {
                STARTED.fetch_add(1, Ordering::Relaxed);
            },
        }];
        let (desk, _folder) = desk();
        let services = AfterTheBoard::start(COUNTS, desk.clone());
        tokio::time::sleep(PATIENCE - Duration::from_millis(1)).await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 0);
        tokio::time::sleep(Duration::from_millis(2)).await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 1);
        drop(services);

        // A core that ends first starts none.
        drop(AfterTheBoard::start(COUNTS, desk.clone()));
        tokio::time::sleep(PATIENCE * 2).await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 1);
        desk.finish().await;
    }

    /// The code of a file without its tests.
    fn code_of(file: &Path) -> String {
        let text = fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        text.split("#[cfg(test)]\nmod tests {").next().unwrap().to_owned()
    }

    #[test]
    fn nothing_else_in_the_core_starts_work_of_its_own() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("core");
        let mut found = Vec::new();
        for entry in fs::read_dir(folder).unwrap() {
            let file = entry.unwrap().path();
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            if name == "tests.rs" || !name.ends_with(".rs") {
                continue;
            }
            let code = code_of(&file);
            let count = code.matches("spawn(").count() + code.matches("spawn_blocking(").count();
            if count > 0 {
                found.push((name, count));
            }
        }
        found.sort();
        let allowed: Vec<(String, usize)> = CORE_WORK
            .iter()
            .map(|(name, count, _)| ((*name).to_owned(), *count))
            .collect();
        assert_eq!(
            found, allowed,
            "a service of the core starts from `SERVICES`, after the board (.claude/rules/rust-start.md)"
        );
    }
}
