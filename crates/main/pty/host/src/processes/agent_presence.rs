//! Whether a session's shell still has an agent under it, read from one list of the computer's processes
//! (`agent-process-presence.ts`). An agent is anything under the shell but a console host.

use kangentic_activity_tracking::background_shell::process_tree::{
    ProcessInfo, has_no_non_console_descendants, is_console_host, walk_descendants,
};
use kangentic_shared_domain::js;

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

/// Linux keeps this much of a program's name, so a longer one is listed cut.
const LINUX_NAME_CHARACTERS: usize = 15;

/// The name a program is listed under: no folder, no extension of Windows, in lower case. The path can come from
/// either kind of computer.
fn listed_name_of(program_path: &str) -> String {
    let file_name = program_path.rsplit(['\\', '/']).next().unwrap_or("");
    let name = file_name.to_lowercase();
    let extensions = [".exe", ".cmd", ".bat", ".ps1"];
    let bare = extensions
        .iter()
        .find_map(|extension| name.strip_suffix(extension));
    bare.unwrap_or(&name).to_owned()
}

/// `isLaunchedProgramUnder`: whether the program a start typed runs under the shell. A shell that is still in
/// its profile has other programs under it, such as git or a prompt's theme, so only the program's own name
/// counts. A profile runs `node` too, so an agent that is listed as `node` is not found.
#[must_use]
pub fn is_launched_program_under(
    rows: &[HostProcessInfo],
    shell_pid: u32,
    program_path: Option<&str>,
) -> bool {
    let listed_name = listed_name_of(program_path.unwrap_or(""));
    if listed_name.is_empty() {
        return false;
    }
    let cut_name = js::first_units(&listed_name, LINUX_NAME_CHARACTERS);
    let all: Vec<ProcessInfo> = rows.iter().map(ProcessInfo::from).collect();
    walk_descendants(&all, shell_pid)
        .iter()
        .any(|row| row.comm == listed_name || row.comm == cut_name)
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

    /// The cases of the desktop app's own test at d1b1d8652.
    #[test]
    fn finds_the_launched_program_by_its_own_name_alone() {
        let under = |comm: &str, program: Option<&str>| {
            let rows = [row(SHELL, 1, "pwsh"), row(110, SHELL, comm)];
            is_launched_program_under(&rows, SHELL, program)
        };
        let long = "/opt/a-very-long-agent-name";
        let cases = [
            ("codex", Some("C:\\tools\\Codex.exe"), true),
            ("codex", Some("/usr/local/bin/codex"), true),
            ("codex", Some("C:/tools/codex.CMD"), true),
            ("codex", Some("codex.ps1"), true),
            ("a-very-long-age", Some(long), true),
            ("a-very-long", Some(long), false),
            ("git", Some("/usr/local/bin/codex"), false),
            ("node", Some("/usr/local/bin/codex"), false),
            ("codex", Some("/usr/local/bin/"), false),
            ("codex", None, false),
        ];
        for (comm, program, found) in cases {
            assert_eq!(under(comm, program), found, "{comm} {program:?}");
        }
        let beside_the_shell = [row(SHELL, 1, "pwsh"), row(110, 1, "codex")];
        assert!(!is_launched_program_under(
            &beside_the_shell,
            SHELL,
            Some("codex")
        ));
        let below_another = [
            row(SHELL, 1, "pwsh"),
            row(110, SHELL, "cmd"),
            row(120, 110, "codex"),
        ];
        assert!(is_launched_program_under(
            &below_another,
            SHELL,
            Some("codex")
        ));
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
