//! Whether the process Chromium forks its GPU process from on Linux was still there when it gave up on the GPU,
//! with two numbers that say whether a fork could have failed.
//!
//! It is the browser's own child with `--type=zygote --no-zygote-sandbox`. All of it is read from `/proc`, and
//! what cannot be read is unknown.

use std::sync::{Arc, Mutex};

use indexmap::IndexSet;
use kangentic_agent_common::files::{Files, is_not_found};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::Serialize;

use crate::lock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ZygoteState {
    Alive,
    Dead,
    Unknown,
}

impl ZygoteState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Alive => "alive",
            Self::Dead => "dead",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxProcessSnapshot {
    pub zygote: ZygoteState,
    /// How many threads and processes the whole system has.
    pub scheduling_entities: Option<Number>,
    /// How many of them this user may have, as `/proc/self/limits` has it: a number, or `unlimited`.
    pub max_user_processes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatFields {
    pub state: String,
    pub parent_pid: i64,
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    js::trim(text)
        .split(js::is_space)
        .filter(|word| !word.is_empty())
}

/// Reads `/proc/<pid>/stat`. The name of the command stands in parentheses and can hold spaces and
/// parentheses itself, so the fields start after the last one.
#[must_use]
pub fn parse_proc_stat(content: &str) -> Option<StatFields> {
    let (_, fields) = content.rsplit_once(')')?;
    let mut fields = words(fields);
    Some(StatFields {
        state: fields.next()?.to_owned(),
        parent_pid: fields.next()?.parse().ok()?,
    })
}

fn has_zygote_flags(files: &dyn Files, proc_root: &str, pid: i64) -> bool {
    let Ok(command_line) = files.read_text(&format!("{proc_root}/{pid}/cmdline")) else {
        return false;
    };
    // A process that wrote its own title has spaces where the others have a zero byte.
    let is_break = |character| character == '\0' || js::is_space(character);
    let has = |flag| {
        command_line
            .split(is_break)
            .any(|argument| argument == flag)
    };
    has("--type=zygote") && has("--no-zygote-sandbox")
}

/// The browser's children, as each of its threads lists them. `None` where the kernel has no such lists.
fn children_from_tasks(
    files: &dyn Files,
    proc_root: &str,
    browser_pid: u32,
) -> Option<IndexSet<i64>> {
    let tasks = format!("{proc_root}/{browser_pid}/task");
    let mut children = None;
    for task in files.names_in(&tasks).ok()? {
        if let Ok(listed) = files.read_text(&format!("{tasks}/{task}/children")) {
            let pids = words(&listed)
                .filter_map(|pid| pid.parse::<i64>().ok())
                .filter(|pid| *pid > 0);
            children.get_or_insert_with(IndexSet::new).extend(pids);
        }
    }
    children
}

/// Every process whose parent is the browser, with a read for each process there is.
fn children_by_scan(files: &dyn Files, proc_root: &str, browser_pid: u32) -> IndexSet<i64> {
    let names = files.names_in(proc_root).unwrap_or_default();
    let is_child = |name: &&String| {
        let stat = files.read_text(&format!("{proc_root}/{name}/stat"));
        let fields = stat.ok().and_then(|stat| parse_proc_stat(&stat));
        fields.is_some_and(|fields| fields.parent_pid == i64::from(browser_pid))
    };
    let processes = names.iter().filter(|name| js::is_digits(name));
    processes
        .filter(is_child)
        .filter_map(|name| name.parse().ok())
        .collect()
}

/// The browser's zygote that runs with no sandbox. The GPU process has the same flags, but is the zygote's
/// child and not the browser's.
#[must_use]
pub fn find_unsandboxed_zygote_pid(
    files: &dyn Files,
    proc_root: &str,
    browser_pid: u32,
) -> Option<i64> {
    let children = children_from_tasks(files, proc_root, browser_pid)
        .unwrap_or_else(|| children_by_scan(files, proc_root, browser_pid));
    children
        .into_iter()
        .find(|child| has_zygote_flags(files, proc_root, *child))
}

/// A zygote is dead when it is gone, when nobody has collected it yet, and when its number belongs to a
/// process with another parent.
#[must_use]
pub fn read_zygote_state(
    files: &dyn Files,
    proc_root: &str,
    zygote_pid: i64,
    browser_pid: u32,
) -> ZygoteState {
    let content = match files.read_text(&format!("{proc_root}/{zygote_pid}/stat")) {
        Ok(content) => content,
        Err(error) if is_not_found(&error) => return ZygoteState::Dead,
        Err(_) => return ZygoteState::Unknown,
    };
    match parse_proc_stat(&content) {
        None => ZygoteState::Unknown,
        Some(fields) if matches!(fields.state.as_str(), "Z" | "X") => ZygoteState::Dead,
        Some(fields) if fields.parent_pid != i64::from(browser_pid) => ZygoteState::Dead,
        Some(_) => ZygoteState::Alive,
    }
}

fn scheduling_entities(files: &dyn Files, proc_root: &str) -> Option<Number> {
    let load_average = files.read_text(&format!("{proc_root}/loadavg")).ok()?;
    let total = words(&load_average).nth(3)?.split('/').nth(1)?;
    // `Number('')` is 0.
    let total: i64 = if total.is_empty() {
        0
    } else {
        total.parse().ok()?
    };
    Some(total.into())
}

fn max_user_processes(files: &dyn Files, proc_root: &str) -> Option<String> {
    let limits = files.read_text(&format!("{proc_root}/self/limits")).ok()?;
    let row = limits
        .split('\n')
        .find_map(|line| line.strip_prefix("Max processes"))?;
    words(row).next().map(str::to_owned)
}

/// Looks for the zygote once, while the GPU still works, and says later how it is.
pub struct LinuxGpuZygoteProbe {
    files: Arc<dyn Files>,
    browser_pid: u32,
    proc_root: String,
    /// `None` until it was looked for.
    zygote_pid: Mutex<Option<Option<i64>>>,
}

impl LinuxGpuZygoteProbe {
    /// `proc_root` is `/proc`, outside tests.
    #[must_use]
    pub fn new(files: Arc<dyn Files>, browser_pid: u32, proc_root: &str) -> Self {
        Self {
            files,
            browser_pid,
            proc_root: proc_root.to_owned(),
            zygote_pid: Mutex::default(),
        }
    }

    /// Finds the zygote and remembers it. Only the first call looks, because a dead one cannot be found.
    pub fn discover(&self) {
        lock(&self.zygote_pid).get_or_insert_with(|| {
            find_unsandboxed_zygote_pid(&*self.files, &self.proc_root, self.browser_pid)
        });
    }

    /// How it is now.
    #[must_use]
    pub fn snapshot(&self) -> LinuxProcessSnapshot {
        let zygote_pid = lock(&self.zygote_pid).flatten();
        let files = &*self.files;
        LinuxProcessSnapshot {
            zygote: zygote_pid.map_or(ZygoteState::Unknown, |pid| {
                read_zygote_state(files, &self.proc_root, pid, self.browser_pid)
            }),
            scheduling_entities: scheduling_entities(files, &self.proc_root),
            max_user_processes: max_user_processes(files, &self.proc_root),
        }
    }
}
