//! What the core does by itself: watching, fetching, searching, looking for agents. All of it begins once the board
//! can be used, so none of it makes the start longer. It also waits for the user's login shell, because what a service
//! starts gets the variables that the shell sets. How to add one: `.claude/rules/rust-start.md`.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;
use tokio::task::AbortHandle;

use crate::marks::mark;
use crate::thread::DeskThread;

/// A window that never shows its board does not keep the services from starting for longer than this.
const PATIENCE: Duration = Duration::from_secs(5);

pub struct Service {
    /// For the log.
    pub name: &'static str,
    /// Starts it and returns at once. It runs in a task or on a thread of its own.
    pub start: fn(&DeskThread),
}

/// The rest of what opening a project does: its clean-up, its fetches, its pull requests and its search.
pub const OPEN_PROJECT: &str = "the open project";
/// The process that has the terminals. There is one only where agents start.
pub const TERMINAL_HOST: &str = "the terminals";
/// The connections to the computers of the user. Only the test container makes any.
pub const HOSTS: &str = "the hosts";
/// The link to the paired phones. Only the test container has one.
pub const PHONES: &str = "the phones";
/// Which servers are GitLab's or Bitbucket's.
pub const SIGN_INS: &str = "the sign-ins";
pub const SEARCH_INDEX: &str = "the search index";
/// The version of the agent that the project's cards start with. Only where `may_start.rs` lets agents start.
pub const AGENT_AHEAD: &str = "the project's agent";
/// Starts the tasks of the workflows, and looks for turns that hang. Only where `may_start.rs` lets agents start.
pub const WORKFLOWS: &str = "the workflows";
/// The server that agents ask.
pub const TOOL_SERVER: &str = "the tool server";
/// What the original's `index.ts` does by itself: updates, announcements, the other projects, and the measuring.
pub const PROGRAM: &str = "the program";

/// What the Electron app left in the home folder on Linux.
pub const OLD_APP: &str = "the old app's versions";

/// Every service, in the order they start. The parts of the core leave them with `Registry::after_the_board`.
pub const SERVICES: &[Service] = &[
    // First, because an agent that comes back needs it.
    Service {
        name: TERMINAL_HOST,
        start: |desk| desk.start_service(TERMINAL_HOST),
    },
    Service {
        name: HOSTS,
        start: |desk| desk.start_service(HOSTS),
    },
    Service {
        name: PHONES,
        start: |desk| desk.start_service(PHONES),
    },
    Service {
        name: SEARCH_INDEX,
        start: |desk| desk.start_service(SEARCH_INDEX),
    },
    Service {
        name: OPEN_PROJECT,
        start: |desk| desk.start_service(OPEN_PROJECT),
    },
    Service {
        name: AGENT_AHEAD,
        start: |desk| desk.start_service(AGENT_AHEAD),
    },
    Service {
        name: WORKFLOWS,
        start: |desk| desk.start_service(WORKFLOWS),
    },
    Service {
        name: SIGN_INS,
        start: |desk| desk.start_service(SIGN_INS),
    },
    Service {
        name: TOOL_SERVER,
        start: |desk| desk.start_service(TOOL_SERVER),
    },
    Service {
        name: PROGRAM,
        start: |desk| desk.start_service(PROGRAM),
    },
    Service {
        name: OLD_APP,
        start: |desk| desk.start_service(OLD_APP),
    },
];

/// Starts the services once, when somebody says that the board can be used. They do not start after this is dropped.
pub struct AfterTheBoard {
    can_be_used: Arc<Notify>,
    waiting: AbortHandle,
}

impl AfterTheBoard {
    /// `variables` ends once the variables are the ones the core goes on with. It is not asked before the board.
    pub fn start(
        services: &'static [Service],
        desk: DeskThread,
        variables: impl Future<Output = ()> + Send + 'static,
    ) -> Self {
        let can_be_used = Arc::new(Notify::new());
        let told = Arc::clone(&can_be_used);
        let waiting = tokio::spawn(async move {
            if tokio::time::timeout(PATIENCE, told.notified())
                .await
                .is_err()
            {
                tracing::error!(
                    "[start] no window has said that its board can be used, so the services start now"
                );
            }
            variables.await;
            mark("core-services-start");
            for service in services {
                tracing::info!("[start] {}", service.name);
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
    use tokio::sync::oneshot;

    /// A desk, whose databases are open. The folder goes when it is dropped.
    fn desk() -> (DeskThread, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        (
            DeskThread::start(&guard, Handle::current()).unwrap(),
            folder,
        )
    }

    async fn let_others_run() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_service_starts_when_the_board_can_be_used_and_the_login_shell_has_answered_and_only_once()
     {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        const COUNTS: &[Service] = &[Service {
            name: "counts",
            start: |_| {
                STARTED.fetch_add(1, Ordering::Relaxed);
            },
        }];
        let (desk, _folder) = desk();
        let (answered, answer) = oneshot::channel::<()>();
        let login_shell = async move { answer.await.unwrap() };
        let services = AfterTheBoard::start(COUNTS, desk.clone(), login_shell);
        let_others_run().await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 0);
        services.board_can_be_used();
        services.board_can_be_used();
        let_others_run().await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 0);
        answered.send(()).unwrap();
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
        let services = AfterTheBoard::start(COUNTS, desk.clone(), async {});
        tokio::time::sleep(PATIENCE - Duration::from_millis(1)).await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 0);
        tokio::time::sleep(Duration::from_millis(2)).await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 1);
        drop(services);

        // A core that ends first starts none.
        drop(AfterTheBoard::start(COUNTS, desk.clone(), async {}));
        tokio::time::sleep(PATIENCE * 2).await;
        assert_eq!(STARTED.load(Ordering::Relaxed), 1);
        desk.finish().await;
    }

    /// The code of a file without its tests.
    fn code_of(file: &Path) -> String {
        let text = fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        // Tests that lend a stand-in to other files are `pub`.
        let text = text.replace("\npub mod tests {", "\nmod tests {");
        text.split("#[cfg(test)]\nmod tests {")
            .next()
            .unwrap()
            .to_owned()
    }

    /// What only the page has. Its questions wait in `first_link.rs`.
    const OF_THE_PAGE: [&str; 5] = [
        "app/src/screen",
        "app/src/screen.rs",
        "app/src/page/root.rs",
        "app/src/page/first_board.rs",
        "app/src/page/first_link.rs",
    ];

    /// Work of the core that lies in the crate of its subject.
    const OF_THE_CORE_ELSEWHERE: [&str; 14] = [
        "main/agent/common/src/elsewhere.rs",
        "main/agent/core/src/agent_ahead.rs",
        "main/diagnostics/src/memory/memory_pools.rs",
        "main/diagnostics/src/memory/process_list.rs",
        "main/git/core/src/history/repository_config.rs",
        "main/git/worktrees/src/git/only_git.rs",
        "main/git/worktrees/src/worktree_copy/worktree_copies_here.rs",
        "main/ipc/handlers/src/browser/captures.rs",
        "main/ipc/handlers/src/issue_links.rs",
        "main/ipc/handlers/src/register_all/message_failures.rs",
        "main/ipc/handlers/src/register_all/nothing_yet.rs",
        "main/ipc/handlers/src/sessions/reported_starts.rs",
        "main/pty/lifecycle/src/wsl.rs",
        "main/workflows/src/engine/workflow_plan.rs",
    ];

    /// What starts work, or another program.
    const STARTS: [&str; 4] = ["spawn(", "spawn_local(", "spawn_blocking(", "Command::new("];

    fn starts_in(line: &str) -> usize {
        STARTS.iter().map(|start| line.matches(start).count()).sum()
    }

    /// A function can be named like what it stands in for, and that starts nothing.
    fn is_signature(line: &str) -> bool {
        let line = line.trim_start();
        ["fn ", "pub fn ", "async fn "]
            .iter()
            .any(|start| line.starts_with(start))
    }

    /// How often each file of `folder` and of the folders in it starts work, by its path from `crates`.
    fn count_starts(folder: &Path, inside: &str, found: &mut Vec<(String, usize)>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = format!("{inside}{}", path.file_name().unwrap().to_string_lossy());
            let is_test = name.ends_with("tests.rs") || name.ends_with("/tests");
            if is_test || OF_THE_PAGE.contains(&name.as_str()) {
                continue;
            }
            if path.is_dir() {
                count_starts(&path, &format!("{name}/"), found);
            } else if name.ends_with(".rs") {
                count_in(&path, name, found);
            }
        }
    }

    fn count_in(file: &Path, name: String, found: &mut Vec<(String, usize)>) {
        let code = code_of(file);
        let count = code
            .lines()
            .filter(|line| !is_signature(line))
            .map(starts_in)
            .sum();
        if count > 0 {
            found.push((name, count));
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
        fs::write(
            inner.join("local.rs"),
            "fn spawn(look: Look) {\n    spawn_local(look);\n}",
        )
        .unwrap();
        fs::create_dir(inner.join("tests")).unwrap();
        fs::write(inner.join("tests").join("one.rs"), "tokio::spawn(look);").unwrap();
        let mut found = Vec::new();
        count_starts(folder.path(), "", &mut found);
        found.sort();
        let names = [
            "core/agents/git.rs",
            "core/agents/local.rs",
            "core/agents/mod.rs",
        ];
        assert_eq!(found, names.map(|name| (name.to_owned(), 1)));
    }

    #[test]
    fn nothing_else_starts_work_of_its_own() {
        let mut found = Vec::new();
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for folder in [
            "app/src/",
            "main/agent/no-agents/src/",
            "main/agent/preview-limits/src/",
            "main/browser/window-panes/src/",
            "main/core/src/",
            "main/program/src/",
            "main/pty/session-access/src/",
            "main/remote/live/src/",
            "main/window/src/",
            "main/window-link/src/",
            "port-tools/preview/src/",
            "shared/app-link/src/",
        ] {
            count_starts(&crates.join(folder), folder, &mut found);
        }
        for name in OF_THE_CORE_ELSEWHERE {
            count_in(&crates.join(name), name.to_owned(), &mut found);
        }
        found.sort();
        let mut allowed: Vec<(String, usize)> = OWN_WORK
            .iter()
            .map(|(name, count, _)| ((*name).to_owned(), *count))
            .collect();
        allowed.sort();
        assert_eq!(
            found, allowed,
            "a service starts from `SERVICES`, after the board (.claude/rules/rust-start.md)"
        );
    }
}
