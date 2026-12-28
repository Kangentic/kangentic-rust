//! Whether a session's shell still has an agent under it, read from one list of the computer's processes
//! (`agent-process-presence.ts`). An agent is anything under the shell but a console host.

use kangentic_activity_tracking::background_shell::process_tree::{
    ProcessInfo, has_no_non_console_descendants, is_console_host, walk_descendants,
};

use crate::protocol::HostProcessInfo;
use crate::words::words;

words! {
    /// `AgentProcessPresence`, a tag of the report on a launch that was given up.
    pub enum AgentProcessPresence {
        /// The agent runs, and has stayed silent.
        Present = "present",
        /// The command has ended.
        Absent = "absent",
        /// The list cannot say.
        Unknown = "unknown",
    }
}

/// `agentProcessPresenceOf`
#[must_use]
pub fn agent_process_presence_of(rows: &[HostProcessInfo], shell_pid: u32) -> AgentProcessPresence {
    if !rows.iter().any(|row| row.pid == shell_pid) {
        // On Windows a kill lands while the list is taken, so the shell can be gone and its agent not.
        let vouched_for = |row: &HostProcessInfo| {
            row.started_by_shell == Some(true) && !is_console_host(&row.comm)
        };
        return if rows.iter().any(vouched_for) {
            AgentProcessPresence::Present
        } else {
            AgentProcessPresence::Unknown
        };
    }
    let all: Vec<ProcessInfo> = rows.iter().map(ProcessInfo::from).collect();
    if has_no_non_console_descendants(&walk_descendants(&all, shell_pid)) {
        AgentProcessPresence::Absent
    } else {
        AgentProcessPresence::Present
    }
}

/// `markShellsChildren`: marks what a shell started that is itself gone from the list. A row that names the
/// shell's pid counts when it was made no earlier than the shell, since a pid is used again.
pub fn mark_shells_children(
    rows: &mut [HostProcessInfo],
    shell_pid: u32,
    shell_started_at_ms: i64,
    started_at_ms_of: impl Fn(u32) -> Option<i64>,
) {
    if rows.iter().any(|row| row.pid == shell_pid) {
        return;
    }
    for row in rows.iter_mut().filter(|row| row.ppid == shell_pid) {
        if started_at_ms_of(row.pid).is_some_and(|started| started >= shell_started_at_ms) {
            row.started_by_shell = Some(true);
        }
    }
}

impl From<&HostProcessInfo> for ProcessInfo {
    fn from(row: &HostProcessInfo) -> Self {
        Self {
            pid: row.pid,
            ppid: row.ppid,
            comm: row.comm.clone(),
        }
    }
}

impl From<ProcessInfo> for HostProcessInfo {
    fn from(info: ProcessInfo) -> Self {
        Self {
            pid: info.pid,
            ppid: info.ppid,
            comm: info.comm,
            started_by_shell: None,
        }
    }
}

/// The cases of `agent-process-presence.test.ts`.
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;

    const SHELL: u32 = 100;

    fn row(pid: u32, ppid: u32, comm: &str) -> HostProcessInfo {
        ProcessInfo {
            pid,
            ppid,
            comm: comm.to_owned(),
        }
        .into()
    }

    fn marked(pid: u32, comm: &str) -> HostProcessInfo {
        HostProcessInfo {
            started_by_shell: Some(true),
            ..row(pid, SHELL, comm)
        }
    }

    #[test]
    fn says_whether_an_agent_runs_under_the_shell() {
        use AgentProcessPresence::{Absent, Present, Unknown};
        let cases = [
            (vec![], Unknown),
            (vec![row(1, 0, "init"), row(200, 1, "node")], Unknown),
            (
                vec![
                    row(SHELL, 1, "bash"),
                    row(110, SHELL, "cmd"),
                    row(120, 110, "node"),
                ],
                Present,
            ),
            (
                vec![row(SHELL, 1, "pwsh"), row(110, SHELL, "conhost")],
                Absent,
            ),
            (vec![row(SHELL, 1, "bash"), row(300, 1, "node")], Absent),
            // The shell is gone from the list, and the host knows whose child this is.
            (vec![marked(200, "claude")], Present),
            // Nothing vouches for this one, and a later owner of the pid may have started it.
            (vec![row(200, SHELL, "claude")], Unknown),
            (vec![marked(200, "conhost")], Unknown),
        ];
        for (rows, presence) in cases {
            assert_eq!(
                agent_process_presence_of(&rows, SHELL),
                presence,
                "{rows:?}"
            );
        }
    }

    #[test]
    fn marks_the_children_the_shell_could_have_started_and_opens_no_other_process() {
        let started = HashMap::from([(200, 4_999), (210, 5_000), (220, 9_000)]);
        let opened = RefCell::new(vec![]);
        let mut rows = vec![
            row(200, SHELL, "left-by-an-earlier-owner"),
            row(210, SHELL, "claude"),
            row(230, SHELL, "gone-before-it-was-read"),
            row(220, 210, "node"),
        ];
        mark_shells_children(&mut rows, SHELL, 5_000, |pid| {
            opened.borrow_mut().push(pid);
            started.get(&pid).copied()
        });
        let shells: Vec<u32> = rows
            .iter()
            .filter(|row| row.started_by_shell == Some(true))
            .map(|row| row.pid)
            .collect();
        assert_eq!(shells, [210]);
        assert_eq!(opened.into_inner(), [200, 210, 230]);
    }

    #[test]
    fn opens_nothing_while_the_shell_is_in_the_list() {
        let rows = vec![row(SHELL, 1, "cmd"), row(210, SHELL, "claude")];
        let mut after = rows.clone();
        mark_shells_children(&mut after, SHELL, 5_000, |_| panic!("opened a process"));
        assert_eq!(after, rows);
    }
}
