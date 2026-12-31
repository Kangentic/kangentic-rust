//! What the system says about the processes of the test container, and the end of one that a test left there.
use std::fs;
use std::path::Path;
use std::process::Command;

use kangentic_run_guard::TestBox;
use serde::Deserialize;

use crate::expect::poll;

/// The parts of what the system says about a process, from its state on. The name before them can have spaces and brackets.
fn about(process: u32) -> Vec<String> {
    let text = fs::read_to_string(format!("/proc/{process}/stat")).unwrap_or_default();
    let rest = text.rsplit_once(')').map_or("", |(_, rest)| rest);
    rest.split_whitespace().map(ToOwned::to_owned).collect()
}

/// Whether it runs. One that has ended keeps its number until somebody asks how, and that is no running one.
pub fn is_running(process: u32) -> bool {
    about(process)
        .first()
        .is_some_and(|state| !matches!(state.as_str(), "Z" | "X"))
}

pub fn parent_of(process: u32) -> Option<u32> {
    about(process).get(1)?.parse().ok()
}

/// Whether it is the first of a group of processes.
pub fn leads_a_group(process: u32) -> bool {
    is_running(process) && about(process).get(2) == Some(&process.to_string())
}

/// When it started, in ticks since the computer did. Another process that gets the same number later has another start.
fn start_of(process: u32) -> Option<String> {
    about(process).into_iter().nth(19)
}

fn parts_of(process: u32, name: &str) -> Vec<String> {
    let text = fs::read(format!("/proc/{process}/{name}")).unwrap_or_default();
    let parts = text.split(|byte| *byte == 0);
    parts
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect()
}

/// The words it was started with.
pub fn command_of(process: u32) -> Vec<String> {
    parts_of(process, "cmdline")
}

/// The variables it was started with, each as `NAME=value`.
pub fn variables_of(process: u32) -> Vec<String> {
    parts_of(process, "environ")
}

/// The number of each process there is.
pub fn all() -> Vec<u32> {
    let entries = fs::read_dir("/proc").expect("the list of processes");
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect()
}

/// Ends a process with no chance to do anything more.
pub fn end(process: u32) {
    kill(&process.to_string());
}

/// Ends all processes of the group that this one leads.
pub fn end_group(leader: u32) {
    kill(&format!("-{leader}"));
}

/// Only in the test container. Anywhere else the number can be that of a program of the user.
fn kill(target: &str) {
    if TestBox::here().is_err() {
        return;
    }
    // It can end by itself at this moment, and that is what this wants.
    let _ = Command::new("kill").args(["-KILL", "--", target]).status();
}

/// What the mock of Claude writes down once it has left a process behind that no living one has started.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Left {
    pub agent_pid: u32,
    /// What started the process, and ended at once.
    pub launcher_pid: u32,
    pub survivor_pid: u32,
    /// Whose it is, as the process found it in its variables: a task, or a Command Terminal.
    pub tag: Option<String>,
    #[serde(skip)]
    start: Option<String>,
}

impl Left {
    /// Waits until the mock has written this file. A process that is still there when this goes is ended, because a case can fail.
    #[track_caller]
    pub fn wait(file: &Path, limit: u64) -> Self {
        let read =
            || -> Option<Self> { serde_json::from_str(&fs::read_to_string(file).ok()?).ok() };
        let mut left = poll(read)
            .timeout(limit)
            .until(Option::is_some)
            .expect("what the mock left");
        left.start = start_of(left.survivor_pid);
        left
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        let process = self.survivor_pid;
        if is_running(process) && self.start.is_some() && start_of(process) == self.start {
            end(process);
        }
    }
}
