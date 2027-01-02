//! The list of processes, and the watcher.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{load, steps};
use crate::background_shell::process_tree::{
    ProcessIndexByParent, ProcessInfo, has_no_non_console_descendants, is_console_host,
    is_shell_like, parse_posix_ps, parse_windows_csv, topmost_shells,
};
use crate::background_shell::{
    BgShellHost, BgShellWatcher, BgShellWatcherOptions, OutputFileSample, OutputFiles,
    ProcessProbe, RootProcess,
};
use crate::timers::{Clock, ManualClock};

#[test]
fn program_kinds() {
    for case in load("program-kinds") {
        let comm: String = case.argument(0);
        case.assert_returns(&[is_shell_like(&comm), is_console_host(&comm)]);
    }
}

#[test]
fn process_trees() {
    for case in load("process-trees") {
        let all: Vec<ProcessInfo> = case.argument(0);
        let descendants = ProcessIndexByParent::new(&all).descendants(case.argument(1));
        case.assert_returns(&json!({
            "descendants": descendants,
            "topmostShells": topmost_shells(&descendants),
            "empty": has_no_non_console_descendants(descendants.iter().copied()),
        }));
    }
}

#[test]
fn process_rows() {
    for case in load("windows-process-rows") {
        case.assert_returns(&parse_windows_csv(&case.argument::<String>(0)));
    }
    for case in load("posix-process-rows") {
        case.assert_returns(&parse_posix_ps(&case.argument::<String>(0)));
    }
}

#[derive(Clone, Default, Deserialize)]
struct Shells {
    named: Vec<String>,
    unnamed: u32,
}

/// A story's `roots`: a number here, `null` on a host, and no entry without a terminal.
pub(super) fn root_of(
    mut roots: HashMap<String, Option<u32>>,
    session_id: &str,
) -> Option<RootProcess> {
    let root = roots.remove(session_id)?;
    Some(root.map_or(RootProcess::OnHost, RootProcess::Here))
}

type ListDone = Box<dyn FnOnce(Vec<ProcessInfo>)>;
type HeldList = (ListDone, Vec<ProcessInfo>);

/// The computer and the engine: facts a story sets, and the calls the watcher made back.
struct World {
    clock: Rc<ManualClock>,
    /// The list that is on its way until the step `release`.
    held: RefCell<Option<HeldList>>,
    facts: RefCell<HashMap<String, Value>>,
    shells: RefCell<HashMap<String, Shells>>,
    calls: RefCell<Vec<Value>>,
}

impl World {
    fn fact<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        let facts = self.facts.borrow();
        let value = facts.get(name).cloned();
        value.map_or_else(T::default, |value| serde_json::from_value(value).unwrap())
    }

    fn note(&self, mut call: Value) {
        call.as_array_mut()
            .unwrap()
            .push(json!(self.clock.now_ms()));
        self.calls.borrow_mut().push(call);
    }

    fn shells_of(&self, session_id: &str) -> Shells {
        self.shells
            .borrow()
            .get(session_id)
            .cloned()
            .unwrap_or_default()
    }

    fn drops(&self, name: &str, session_id: &str, shell_id: &str) {
        self.note(json!([name, session_id, shell_id]));
        if let Some(shells) = self.shells.borrow_mut().get_mut(session_id) {
            shells.named.retain(|named| named != shell_id);
        }
    }

    fn sample_of(&self, file: &str) -> Option<OutputFileSample> {
        let files: HashMap<String, Value> = self.fact("files");
        files.get(file).map(|sample| OutputFileSample {
            size_bytes: sample["sizeBytes"].as_u64().unwrap(),
            mtime_ms: sample["mtimeMs"].as_f64().unwrap(),
        })
    }
}

impl ProcessProbe for World {
    fn is_alive(&self, pid: u32) -> bool {
        self.fact::<Vec<u32>>("alive").contains(&pid)
            || self
                .fact::<Vec<ProcessInfo>>("processes")
                .iter()
                .any(|info| info.pid == pid)
    }

    fn list_all(&self, done: ListDone) {
        self.note(json!(["list"]));
        let all = if self.fact("fails") {
            Vec::new()
        } else {
            self.fact("processes")
        };
        if self.fact("held") {
            *self.held.borrow_mut() = Some((done, all));
        } else {
            done(all);
        }
    }

    fn dispose(&self) {
        self.note(json!(["disposeProbe"]));
    }
}

impl OutputFiles for World {
    fn sample(&self, file: &Path) -> Option<OutputFileSample> {
        self.sample_of(file.to_str().unwrap())
    }
}

impl BgShellHost for World {
    fn root_process(&self, session_id: &str) -> Option<RootProcess> {
        root_of(self.fact("roots"), session_id)
    }

    fn active_shell_count(&self, session_id: &str) -> u32 {
        let shells = self.shells_of(session_id);
        u32::try_from(shells.named.len()).unwrap() + shells.unnamed
    }

    fn named_shell_ids(&self, session_id: &str) -> Vec<String> {
        self.shells_of(session_id).named
    }

    fn pending_tool_count(&self, session_id: &str) -> u32 {
        let tools: HashMap<String, u32> = self.fact("tools");
        tools.get(session_id).copied().unwrap_or_default()
    }

    fn shell_output_file(&self, _session_id: &str, shell_id: &str) -> Option<PathBuf> {
        self.sample_of(shell_id).map(|_| shell_id.into())
    }

    fn terminated_shells_in_transcript(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Vec<String> {
        self.note(json!(["transcript", session_id, shell_ids]));
        let terminated: Vec<String> = self.fact("terminated");
        shell_ids
            .iter()
            .filter(|shell_id| terminated.contains(shell_id))
            .cloned()
            .collect()
    }

    fn reports_shell_ends(&self, session_id: &str) -> bool {
        let reports: Vec<String> = self.fact("reportsEnds");
        reports.iter().any(|each| each == session_id)
    }

    fn ledger_only_shell_ids(&self, _session_id: &str) -> Vec<String> {
        self.fact("ledger")
    }

    fn is_agent_absence_candidate(&self, session_id: &str) -> bool {
        let candidates: Vec<String> = self.fact("candidates");
        candidates.iter().any(|candidate| candidate == session_id)
    }

    fn end_expired_holders(&self, session_id: &str) {
        self.note(json!(["expire", session_id]));
    }

    fn on_natural_exit(&self, session_id: &str, exited_count: u32) {
        self.note(json!(["naturalExit", session_id, exited_count]));
        self.shells
            .borrow_mut()
            .get_mut(session_id)
            .unwrap()
            .unnamed -= exited_count;
    }

    fn on_shell_pid_exited(&self, session_id: &str, shell_id: &str) {
        self.drops("pidExited", session_id, shell_id);
    }

    fn on_named_shell_terminated(&self, session_id: &str, shell_id: &str) {
        self.drops("terminated", session_id, shell_id);
    }

    fn on_ledger_shell_terminated(&self, session_id: &str, shell_id: &str) {
        self.note(json!(["ledgerTerminated", session_id, shell_id]));
    }

    fn on_root_process_died(&self, session_id: &str) {
        self.note(json!(["rootDied", session_id]));
    }

    fn on_agent_process_absent(&self, session_id: &str) {
        self.note(json!(["agentAbsent", session_id]));
    }

    fn on_shells_observed_alive(&self, session_id: &str) {
        self.note(json!(["observedAlive", session_id]));
    }
}

/// Besides the answers, this proves that every kind of call was made at least once.
#[test]
fn bg_shell_watcher() {
    let mut kinds: HashMap<String, usize> = HashMap::new();
    for case in load("newer/bg-shell-watcher") {
        let (clock, timers) = ManualClock::with_timers();
        let world = Rc::new(World {
            clock,
            held: RefCell::default(),
            facts: RefCell::default(),
            shells: RefCell::default(),
            calls: RefCell::default(),
        });
        let options = BgShellWatcherOptions::default();
        let watcher = BgShellWatcher::new(
            timers.clone(),
            world.clone(),
            world.clone(),
            world.clone(),
            options,
        );
        let mut answers = Vec::new();
        for step in steps(&case) {
            match step.method.as_str() {
                "advance" => world.clock.advance(&timers, step.argument(0)),
                "release" => {
                    let held = world.held.take();
                    if let Some((done, all)) = held {
                        done(all);
                    }
                }
                "set" if step.text(0) == "shells" => *world.shells.borrow_mut() = step.argument(1),
                "set" => {
                    world
                        .facts
                        .borrow_mut()
                        .insert(step.text(0), step.argument(1));
                }
                "registerSession" => watcher.register_session(&step.text(0)),
                "unregisterSession" => watcher.unregister_session(&step.text(0)),
                "requestAgentAbsenceCheck" => watcher.request_agent_absence_check(&step.text(0)),
                "cancelAgentAbsenceCheck" => watcher.cancel_agent_absence_check(&step.text(0)),
                "registerShellPid" => {
                    watcher.register_shell_pid(&step.text(0), &step.text(1), step.argument(2));
                }
                "noteBackgroundShellStarted" => {
                    watcher.note_background_shell_started(
                        &step.text(0),
                        &step.text(1),
                        step.argument(2),
                    );
                }
                "noteCommandAnnounced" => watcher.note_command_announced(&step.text(0)),
                "dispose" => watcher.dispose(),
                other => panic!("{other}"),
            }
            let calls = world.calls.take();
            for call in &calls {
                *kinds
                    .entry(call[0].as_str().unwrap().to_owned())
                    .or_default() += 1;
            }
            answers.push(calls);
        }
        case.assert_returns(&answers);
    }
    assert_eq!(kinds.len(), 11, "{kinds:?}");
}
