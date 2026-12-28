//! Reads a list of the computer's processes: who started whom, and which of them are shells.

use std::collections::{HashMap, HashSet, VecDeque};

use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};

/// One process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    /// The program's file name in lower case: `bash`, `node`.
    pub comm: String,
}

/// The processes of one list by the process that started them. Many walks share one.
#[derive(Debug, Default)]
pub struct ProcessIndexByParent<'list>(HashMap<u32, Vec<&'list ProcessInfo>>);

impl<'list> ProcessIndexByParent<'list> {
    #[must_use]
    pub fn new(all: &'list [ProcessInfo]) -> Self {
        let mut by_parent: HashMap<u32, Vec<&ProcessInfo>> = HashMap::new();
        for info in all {
            by_parent.entry(info.ppid).or_default().push(info);
        }
        Self(by_parent)
    }

    /// Everything `root_pid` started, and what those started, nearest first.
    #[must_use]
    pub fn descendants(&self, root_pid: u32) -> Vec<&'list ProcessInfo> {
        let mut result = Vec::new();
        let mut visited = HashSet::new();
        let mut queue = VecDeque::from([root_pid]);
        while let Some(parent) = queue.pop_front() {
            if !visited.insert(parent) {
                continue;
            }
            for child in self.0.get(&parent).into_iter().flatten() {
                if !visited.contains(&child.pid) {
                    result.push(*child);
                    queue.push_back(child.pid);
                }
            }
        }
        result
    }
}

/// [`ProcessIndexByParent::descendants`] for a caller with one root.
#[must_use]
pub fn walk_descendants(all: &[ProcessInfo], root_pid: u32) -> Vec<ProcessInfo> {
    let descendants = ProcessIndexByParent::new(all).descendants(root_pid);
    descendants.into_iter().cloned().collect()
}

/// The program names an agent's background command runs under.
const SHELLS: [&str; 7] = ["bash", "sh", "zsh", "fish", "cmd", "pwsh", "powershell"];

/// The programs Windows runs for each console. They are no work of an agent's.
const CONSOLE_HOSTS: [&str; 2] = ["conhost", "openconsole"];

fn is_one_of(comm: &str, names: &[&str]) -> bool {
    let comm = comm.to_lowercase();
    names.contains(&comm.strip_suffix(".exe").unwrap_or(&comm))
}

#[must_use]
pub fn is_shell_like(comm: &str) -> bool {
    is_one_of(comm, &SHELLS)
}

#[must_use]
pub fn is_console_host(comm: &str) -> bool {
    is_one_of(comm, &CONSOLE_HOSTS)
}

/// Whether nothing real runs there. A terminal's root is its shell, and the agent runs below it, so this
/// says that the agent has ended.
#[must_use]
pub fn has_no_non_console_descendants<'list>(
    descendants: impl IntoIterator<Item = &'list ProcessInfo>,
) -> bool {
    descendants
        .into_iter()
        .all(|descendant| is_console_host(&descendant.comm))
}

/// The shells that no shell started directly. `bash` running `cmd` is one background shell.
///
/// Only the direct parent counts. An agent's own program is often started through a `cmd` shim, which would
/// otherwise hide each shell the agent starts.
#[must_use]
pub fn topmost_shells<'list>(descendants: &[&'list ProcessInfo]) -> Vec<&'list ProcessInfo> {
    let by_pid: HashMap<u32, &ProcessInfo> =
        descendants.iter().map(|info| (info.pid, *info)).collect();
    let started_by_shell = |info: &ProcessInfo| {
        by_pid
            .get(&info.ppid)
            .is_some_and(|parent| is_shell_like(&parent.comm))
    };
    descendants
        .iter()
        .copied()
        .filter(|info| is_shell_like(&info.comm) && !started_by_shell(info))
        .collect()
}

/// Reads what `PowerShell`'s `ConvertTo-Csv` writes for `ProcessId,ParentProcessId,Name`.
#[must_use]
pub fn parse_windows_csv(csv: &str) -> Vec<ProcessInfo> {
    let rows = csv
        .split('\n')
        .filter(|line| !line.trim().is_empty())
        .skip(1);
    rows.filter_map(|line| {
        let fields = csv_fields(line.strip_suffix('\r').unwrap_or(line));
        let [pid, ppid, name, ..] = fields.as_slice() else {
            return None;
        };
        let name = name.to_lowercase();
        Some(ProcessInfo {
            pid: leading_number(pid)?,
            ppid: leading_number(ppid)?,
            comm: name.strip_suffix(".exe").unwrap_or(&name).to_owned(),
        })
    })
    .collect()
}

fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                characters.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            other => field.push(other),
        }
    }
    fields.push(field);
    fields
}

/// `Number.parseInt(text, 10)`, for a number a process can have.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the range is checked"
)]
fn leading_number(text: &str) -> Option<u32> {
    let number = js::parse_int(text)?;
    (0.0..=f64::from(u32::MAX))
        .contains(&number)
        .then_some(number as u32)
}

/// Reads what `ps -A -o pid=,ppid=,comm=` writes.
#[must_use]
pub fn parse_posix_ps(output: &str) -> Vec<ProcessInfo> {
    output.split('\n').filter_map(posix_row).collect()
}

fn posix_row(line: &str) -> Option<ProcessInfo> {
    let (pid, rest) = line.trim().split_once(char::is_whitespace)?;
    let (ppid, path) = rest.trim_start().split_once(char::is_whitespace)?;
    if !js::is_digits(pid) || !js::is_digits(ppid) {
        return None;
    }
    let path = path.trim();
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    Some(ProcessInfo {
        pid: pid.parse().ok()?,
        ppid: ppid.parse().ok()?,
        comm: name.to_lowercase(),
    })
}
