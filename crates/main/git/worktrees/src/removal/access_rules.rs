//! Takes the access rules of macOS off a worktree that is being deleted.
//!
//! A rule that denies `delete` or `delete_child` refuses a delete with `EACCES`, and `chmod` with a mode leaves it in
//! place. What is left of the worktree is a few folders by then, so one command reaches them all.

use std::time::Duration;

use kangentic_agent_common::utility_process::off_main_exec::{ExecOptions, exec_run_failure_of};

use crate::worktrees::Worktrees;

/// A move of the whole project waits for the delete.
const CLEAR_TIMEOUT: Duration = Duration::from_secs(10);

/// Nothing outside of the folder changes. `find` enters no link and, with `-x`, no other volume. `-h` makes `chmod` act on
/// a link itself, should one take the place of a folder in between. A rule belongs to the file and not to its name, and
/// pnpm gives the files of its store a second name in a worktree. So only files with one name are touched.
fn arguments(folder: &str) -> Vec<String> {
    let before = ["-x", folder, "(", "-type", "d", "-o", "-type", "f"];
    let after = ["-links", "1", ")", "-exec", "/bin/chmod", "-h", "-N"];
    let words = before.into_iter().chain(after).chain(["{}", "+"]);
    words.map(str::to_owned).collect()
}

impl Worktrees {
    /// Whether the command ended well. Only for a folder that
    /// [`assert_removed_worktree_entry`](crate::removal::removed_worktrees::assert_removed_worktree_entry) let through.
    pub(crate) async fn clear_access_rules(&self, folder: &str) -> bool {
        let options = ExecOptions {
            timeout: Some(CLEAR_TIMEOUT),
            ..ExecOptions::default()
        };
        let (off_main, arguments) = (&self.git().parts().off_main, arguments(folder));
        let run = off_main.exec_file_async("/usr/bin/find", &arguments, options);
        // The caller deletes again, and treats a refusal then like any other.
        let Err(error) = run.await else { return true };
        let failure = exec_run_failure_of(&error);
        let code = failure.exit_code.map(|code| format!(" {code}"));
        tracing::warn!(
            "[REMOVED-WORKTREES] Could not clear access rules ({}{})",
            failure.kind.as_str(),
            code.unwrap_or_default()
        );
        false
    }
}
