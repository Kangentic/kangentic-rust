//! The list of the computer's processes for the background shell watcher (`host-process-table.ts`).
//!
//! Windows answers it itself. Elsewhere `ps` does, which the spawn service starts. The original starts
//! `PowerShell` for good once the library it calls Windows through does not load. That library is part of this
//! program, so the case has no counterpart, and neither has its report `process_table_fallback`.

use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_pty_output::process_tag::readers::windows::WindowsProcessRow;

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
    use super::*;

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

    // runs-here: it only lists processes.
    #[cfg(windows)]
    #[tokio::test]
    async fn the_real_list_holds_this_program() {
        let rows = list_windows_processes().await;
        assert!(rows.iter().any(|row| row.pid == std::process::id()));
    }
}
