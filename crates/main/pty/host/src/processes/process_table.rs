//! The list of the computer's processes for the background shell watcher (`host-process-table.ts`).
//!
//! Windows answers it itself, until it fails to once. From then on a `PowerShell` does. Elsewhere `ps` always does.
//! The spawn service starts both.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_pty_output::process_tag::readers::windows::WindowsProcessRow;
use kangentic_remote_link::error::RemoteError;

use crate::core::ListAll;
use crate::handled_errors::HostHandledErrors;
use crate::protocol::HandledErrorCode;

/// Every process as Windows itself lists it, or nothing when it did not.
pub type ListWindows = Box<dyn Fn() -> LocalBoxFuture<'static, Vec<WindowsProcessRow>>>;

/// `HostProcessTable`
pub struct HostProcessTable {
    /// On Windows.
    list_windows: Option<ListWindows>,
    /// By a program that is started for it.
    list_slowly: ListAll,
    errors: Arc<HostHandledErrors>,
    /// `toolhelpUnavailable`
    has_failed: Cell<bool>,
}

impl HostProcessTable {
    #[must_use]
    pub const fn new(
        list_windows: Option<ListWindows>,
        list_slowly: ListAll,
        errors: Arc<HostHandledErrors>,
    ) -> Self {
        Self {
            list_windows,
            list_slowly,
            errors,
            has_failed: Cell::new(false),
        }
    }

    async fn list(&self) -> Vec<ProcessInfo> {
        if let Some(list_windows) = self
            .list_windows
            .as_ref()
            .filter(|_| !self.has_failed.get())
        {
            let rows = list_windows().await;
            // This program is one of them, so an empty list is a failure.
            if !rows.is_empty() {
                return rows.iter().map(process_info_of).collect();
            }
            let error = RemoteError::new("Windows listed no process");
            self.errors
                .report(HandledErrorCode::ProcessTableFallback, &error);
            self.has_failed.set(true);
            tracing::warn!(
                "[PTY-HOST] Toolhelp process listing failed; the watcher falls back to the PowerShell probe: {}",
                error.message
            );
        }
        (self.list_slowly)().await
    }

    #[must_use]
    pub fn lister(this: &Rc<Self>) -> ListAll {
        let this = Rc::clone(this);
        Box::new(move || {
            let this = Rc::clone(&this);
            Box::pin(async move { this.list().await })
        })
    }
}

/// `toProcessInfo`: a row as `PowerShell` and `ps` give it.
#[must_use]
pub fn process_info_of(row: &WindowsProcessRow) -> ProcessInfo {
    let name = row.image.to_lowercase();
    ProcessInfo {
        pid: row.pid,
        ppid: row.parent_pid,
        comm: name.strip_suffix(".exe").unwrap_or(&name).to_owned(),
    }
}

/// Every process of this computer, or nothing when Windows did not answer. The list takes some milliseconds,
/// which would hold every terminal, so another thread takes it.
#[cfg(windows)]
pub async fn list_windows_processes() -> Vec<WindowsProcessRow> {
    use kangentic_pty_output::process_tag::readers::system::SystemWindows;
    use kangentic_pty_output::process_tag::readers::windows::WindowsApi;

    let listing = tokio::task::spawn_blocking(|| SystemWindows.list_processes());
    listing.await.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::lock;
    use crate::protocol::HostEvent;

    /// The cases of `host-process-table.test.ts`.
    #[test]
    fn a_row_has_the_name_the_other_lists_give() {
        for (image, comm) in [
            ("Bash.EXE", "bash"),
            ("OpenConsole.exe", "openconsole"),
            ("node", "node"),
            ("my.exe.helper.exe", "my.exe.helper"),
        ] {
            let row = WindowsProcessRow {
                pid: 4_100,
                parent_pid: 4_000,
                image: image.to_owned(),
            };
            let expected = ProcessInfo {
                pid: 4_100,
                ppid: 4_000,
                comm: comm.to_owned(),
            };
            assert_eq!(process_info_of(&row), expected);
        }
    }

    /// `falls back to the PowerShell probe for good once a Toolhelp listing fails`
    #[tokio::test]
    async fn a_list_that_fails_once_is_left_to_the_other_program_from_then_on() {
        let told = Arc::<Mutex<Vec<HostEvent>>>::default();
        let events = Arc::clone(&told);
        let errors = Arc::new(HostHandledErrors::new(Arc::new(move |event| {
            lock(&events).push(event)
        })));
        let asked = Rc::<Cell<u32>>::default();
        let counted = Rc::clone(&asked);
        let row = || WindowsProcessRow {
            pid: 1,
            parent_pid: 0,
            image: "Shell.exe".to_owned(),
        };
        let list_windows: ListWindows = Box::new(move || {
            counted.set(counted.get() + 1);
            let rows = if counted.get() == 1 {
                vec![row()]
            } else {
                Vec::new()
            };
            Box::pin(async { rows })
        });
        let slow = |comm: &str| ProcessInfo {
            pid: 2,
            ppid: 0,
            comm: comm.to_owned(),
        };
        let list_slowly: ListAll = Box::new(move || Box::pin(async move { vec![slow("slow")] }));
        let table = HostProcessTable::new(Some(list_windows), list_slowly, errors);
        let list = HostProcessTable::lister(&Rc::new(table));
        let mut names = Vec::new();
        for _ in 0..3 {
            names.push(list().await[0].comm.clone());
        }
        assert_eq!(names, ["shell", "slow", "slow"]);
        assert_eq!(asked.get(), 2);
        let told = lock(&told);
        assert!(
            matches!(
                told[..],
                [HostEvent::HandledError {
                    code: HandledErrorCode::ProcessTableFallback,
                    ..
                }]
            ),
            "{told:?}"
        );
    }

    // runs-here: it only lists processes.
    #[cfg(windows)]
    #[tokio::test]
    async fn the_real_list_holds_this_program() {
        let rows = list_windows_processes().await;
        assert!(rows.iter().any(|row| row.pid == std::process::id()));
    }
}
