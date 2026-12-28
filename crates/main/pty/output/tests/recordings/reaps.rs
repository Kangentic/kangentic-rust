//! Reaps on a computer that is a list of answers. Nothing here looks at a real process, or stops one.
#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails the test"
)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use kangentic_port_fixtures::Case;
use kangentic_pty_output::process_tag::census::CensusLiveRoot;
use kangentic_pty_output::process_tag::paths::Platform;
use kangentic_pty_output::process_tag::reap::{
    FailedLook, ReapError, Surroundings, census_host_memory, leftover_log_line, probe_task_trees,
    reap_tagged_once, stop_process_tree,
};
use kangentic_pty_output::process_tag::scan::{
    KillStrength, LocalConnectionRead, ProcessIdentity, ProcessReader, ProcessScan, ReaderError,
    ScanOptions, ScanStep, ScannedProcess,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::each_case;
use crate::processes::{RecordedProcess, processes};

/// The computer of one recorded script.
struct Computer {
    script: Value,
    platform: Platform,
    scans: Cell<usize>,
    reads: Cell<usize>,
    calls: RefCell<Vec<String>>,
}

fn pid_list(processes: &[&ScannedProcess]) -> String {
    let pids: Vec<String> = processes
        .iter()
        .map(|scanned| scanned.pid.to_string())
        .collect();
    pids.join(" ")
}

impl Computer {
    fn new(script: Value, platform: Platform) -> Self {
        Self {
            script,
            platform,
            scans: Cell::new(0),
            reads: Cell::new(0),
            calls: RefCell::default(),
        }
    }

    fn note(&self, call: String) {
        self.calls.borrow_mut().push(call);
    }

    /// The next answer of a list, or its last one again.
    fn answer(&self, list: &str, asked: &Cell<usize>) -> Result<Option<&Value>, ReaderError> {
        let answers = self.script[list]
            .as_array()
            .filter(|answers| !answers.is_empty());
        let Some(answers) = answers else {
            return Ok(None);
        };
        let answer = &answers[asked.get().min(answers.len() - 1)];
        asked.set(asked.get() + 1);
        let Some(message) = answer["failed"].as_str() else {
            return Ok(Some(answer));
        };
        let step = match answer["code"].as_str() {
            Some("process_list") => ScanStep::ProcessList,
            Some("window_list") => ScanStep::WindowList,
            Some("connection_list") => ScanStep::ConnectionList,
            _ => return Err(ReaderError::new(message)),
        };
        let cause = serde_json::from_value(answer["cause"].clone()).unwrap();
        Err(ReaderError::at(step, cause, message))
    }
}

impl ProcessReader for Computer {
    fn ready(&self) -> Result<(), ReaderError> {
        let not_ready = self.script["notReady"].as_str();
        not_ready.map_or(Ok(()), |message| Err(ReaderError::new(message)))
    }

    fn scan(&self, options: ScanOptions) -> Result<ProcessScan, ReaderError> {
        let what = if options.read_commit {
            "scan with memory"
        } else {
            "scan"
        };
        self.note(what.to_owned());
        let scan = self
            .answer("scans", &self.scans)?
            .cloned()
            .unwrap_or_default();
        let recorded: Vec<RecordedProcess> =
            serde_json::from_value(scan["processes"].clone()).unwrap();
        Ok(ProcessScan {
            processes: processes(recorded),
            unreadable_count: serde_json::from_value(scan["unreadableCount"].clone()).unwrap(),
        })
    }

    fn kill(&self, target: &ScannedProcess, strength: KillStrength) -> bool {
        let strength = match strength {
            KillStrength::Graceful => "graceful",
            KillStrength::Force => "force",
        };
        self.note(format!("{strength} {}:{}", target.pid, target.start_key));
        let refused = json!(format!("{}:{strength}", target.pid));
        !self.script["refused"]
            .as_array()
            .is_some_and(|list| list.contains(&refused))
    }

    fn describe(&self, targets: &[&ScannedProcess]) -> HashMap<u32, String> {
        self.note(format!("describe {}", pid_list(targets)));
        let label_of = |target: &&ScannedProcess| {
            let label =
                self.script["labels"][format!("{}:{}", target.pid, target.start_key)].as_str()?;
            Some((target.pid, label.to_owned()))
        };
        targets.iter().filter_map(label_of).collect()
    }

    fn is_running(&self, _target: &ProcessIdentity) -> Option<bool> {
        None
    }

    fn connections(
        &self,
        listeners: &[&ScannedProcess],
        clients: &[&ScannedProcess],
    ) -> Result<LocalConnectionRead, ReaderError> {
        self.note(format!(
            "connections {} from {}",
            pid_list(listeners),
            pid_list(clients)
        ));
        let read = self.answer("connections", &self.reads)?;
        Ok(read.map_or_else(LocalConnectionRead::default, |read| {
            serde_json::from_value(read.clone()).unwrap()
        }))
    }
}

impl Surroundings for Computer {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn own_pid(&self) -> u32 {
        5
    }

    fn home_directory(&self) -> Result<String, String> {
        Ok("/home/dev".to_owned())
    }

    fn live_roots(&self) -> Vec<CensusLiveRoot> {
        if let Some(by_scan) = self.script["liveRootsByScan"].as_array() {
            let scan = self.scans.get().clamp(1, by_scan.len());
            return serde_json::from_value(by_scan[scan - 1].clone()).unwrap();
        }
        if let Some(roots) = self.script.get("liveRoots") {
            return serde_json::from_value(roots.clone()).unwrap();
        }
        let pids: Option<Vec<u32>> =
            serde_json::from_value(self.script["liveRootPids"].clone()).unwrap();
        let pids = pids.unwrap_or_default().into_iter();
        pids.map(|pid| CensusLiveRoot { pid, task_id: None })
            .collect()
    }

    fn wait(&self, milliseconds: u64) {
        self.note(format!("wait {milliseconds}"));
    }

    fn report(&self, look: FailedLook, error: &ReapError) {
        let look = serde_json::to_value(look).unwrap();
        self.note(format!("report {}: {error}", look.as_str().unwrap()));
    }
}

fn play<Request: DeserializeOwned, Answer: Serialize>(
    case: &Case,
    platform: Platform,
    run: impl Fn(&Request, &Computer) -> Answer,
) {
    let computer = Computer::new(case.argument(0), platform);
    let request: Request = serde_json::from_value(computer.script["request"].clone()).unwrap();
    let answer = run(&request, &computer);
    case.assert_returns(&json!({ "answer": answer, "calls": *computer.calls.borrow() }));
}

#[test]
fn reaps_as_the_original_does() {
    for (fixture, platform) in [
        ("reap-tagged-once", Platform::Linux),
        ("reap-tagged-once-win32", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            play(case, platform, |request, computer| {
                reap_tagged_once(request, computer, computer)
            });
        });
    }
}

#[test]
fn stops_one_process_as_the_original_does() {
    each_case("stop-process-tree", |case| {
        play(case, Platform::Linux, |request, computer| {
            stop_process_tree(request, computer, computer)
        });
    });
}

#[test]
fn probes_and_measures_as_the_original_does() {
    for (fixture, platform) in [
        ("probe-task-trees", Platform::Linux),
        ("probe-task-trees-win32", Platform::Windows),
    ] {
        each_case(fixture, |case| {
            play(case, platform, |request, computer| {
                probe_task_trees(request, computer, computer)
            });
        });
    }
    each_case("census-host-memory", |case| {
        let platform = if case.argument::<Value>(0)["platform"] == "linux" {
            Platform::Linux
        } else {
            Platform::Windows
        };
        play(case, platform, |request, computer| {
            census_host_memory(request, computer, computer)
        });
    });
}

#[test]
fn writes_the_original_log_lines() {
    each_case("leftover-log-line", |case| {
        case.assert_returns(&leftover_log_line(&case.argument(0)));
    });
}
