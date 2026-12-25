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

    /// The core ends. Services that have not started yet never do.
    pub fn no_longer(&self) {
        self.waiting.abort();
    }
}

impl Drop for AfterTheBoard {
    fn drop(&mut self) {
        self.no_longer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::start_list::OWN_WORK;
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

    /// What only the page has. Its questions wait in `first_link.rs`.
    const OF_THE_PAGE: [&str; 4] = ["screen", "root.rs", "first_board.rs", "first_link.rs"];

    /// What starts work, or another program.
    const STARTS: [&str; 3] = ["spawn(", "spawn_blocking(", "Command::new("];

    /// How often each file of `folder` and of the folders in it starts work, by its path from `src`.
    fn count_starts(folder: &Path, inside: &str, found: &mut Vec<(String, usize)>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = format!("{inside}{}", path.file_name().unwrap().to_string_lossy());
            if OF_THE_PAGE.contains(&name.as_str()) || name.ends_with("tests.rs") {
                continue;
            }
            if path.is_dir() {
                count_starts(&path, &format!("{name}/"), found);
            } else if name.ends_with(".rs") {
                let code = code_of(&path);
                let count = STARTS.iter().map(|start| code.matches(start).count()).sum();
                if count > 0 {
                    found.push((name, count));
                }
            }
        }
    }

    #[test]
    fn a_folder_in_a_folder_is_counted_too() {
        let folder = tempfile::tempdir().unwrap();
        let inner = folder.path().join("core").join("agents");
        fs::create_dir_all(&inner).unwrap();
        fs::write(inner.join("mod.rs"), "thread::spawn(look);").unwrap();
        fs::write(inner.join("git.rs"), "Command::new(git).output();").unwrap();
        fs::write(inner.join("tests.rs"), "tokio::spawn(look);").unwrap();
        let mut found = Vec::new();
        count_starts(folder.path(), "", &mut found);
        found.sort();
        let names = ["core/agents/git.rs", "core/agents/mod.rs"];
        assert_eq!(found, names.map(|name| (name.to_owned(), 1)));
    }

    #[test]
    fn nothing_else_starts_work_of_its_own() {
        let mut found = Vec::new();
        count_starts(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), "", &mut found);
        found.sort();
        let allowed: Vec<(String, usize)> = OWN_WORK
            .iter()
            .map(|(name, count, _)| ((*name).to_owned(), *count))
            .collect();
        assert_eq!(
            found, allowed,
            "a service starts from `SERVICES`, after the board (.claude/rules/rust-start.md)"
        );
    }
}
