//! The Linux reader on a made-up `/proc`.

use std::cell::RefCell;
use std::collections::BTreeSet;

use indexmap::{IndexMap, IndexSet};
use kangentic_port_fixtures::Case;
use kangentic_pty_output::process_tag::connections::{SocketRow, SocketState};
use kangentic_pty_output::process_tag::readers::Signals;
use kangentic_pty_output::process_tag::readers::linux::{
    LinuxReader, ProcError, ProcFiles, address_from_proc_hex, find_tag_in_environ,
    parse_proc_net_tcp, parse_proc_stat,
};
use kangentic_pty_output::process_tag::scan::{
    KillStrength, ProcessReader, ScanOptions, ScannedProcess,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::each_case;
use super::processes::{
    RecordedFiles, RecordedProcess, processes, shown_connections, shown_labels, shown_scan,
};

#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Text(String),
    Link { link: String },
    Failure { error: String },
}

struct RecordedProc {
    entries: IndexMap<String, Entry>,
    reads: RefCell<BTreeSet<String>>,
}

impl RecordedProc {
    fn entry(&self, path: &str) -> Result<Option<&Entry>, ProcError> {
        self.reads.borrow_mut().insert(path.to_owned());
        match self.entries.get(path) {
            Some(Entry::Failure { error }) => Err(match error.as_str() {
                "ENOENT" => ProcError::Missing,
                "ESRCH" => ProcError::Ended,
                other => ProcError::Other(other.to_owned()),
            }),
            entry => Ok(entry),
        }
    }
}

impl ProcFiles for &RecordedProc {
    fn list(&self, folder: &str) -> Result<Vec<String>, ProcError> {
        self.entry(folder)?;
        let start = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let inside = self
            .entries
            .keys()
            .filter_map(|path| path.strip_prefix(&start));
        let names: IndexSet<&str> = inside.filter_map(|path| path.split('/').next()).collect();
        if names.is_empty() {
            return Err(ProcError::Missing);
        }
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    fn read(&self, file: &str) -> Result<Vec<u8>, ProcError> {
        match self.entry(file)? {
            Some(Entry::Text(text)) => Ok(text.clone().into_bytes()),
            _ => Err(ProcError::Missing),
        }
    }

    fn link(&self, file: &str) -> Result<String, ProcError> {
        match self.entry(file)? {
            Some(Entry::Link { link }) => Ok(link.clone()),
            _ => Err(ProcError::Missing),
        }
    }
}

/// Notes each signal, and refuses the pids the recorder refuses.
pub struct RecordedSignals<'a>(pub &'a RefCell<Vec<String>>);

impl Signals for RecordedSignals<'_> {
    fn send(&self, pid: u32, strength: KillStrength, _: &dyn Fn() -> bool) -> bool {
        if pid.is_multiple_of(5) {
            return false;
        }
        let name = match strength {
            KillStrength::Graceful => "SIGTERM",
            KillStrength::Force => "SIGKILL",
        };
        self.0.borrow_mut().push(format!("{name} {pid}"));
        true
    }
}

fn on_proc(case: &Case, work: impl Fn(&dyn ProcessReader) -> Value) {
    let proc = RecordedProc {
        entries: case.argument(0),
        reads: RefCell::default(),
    };
    let signals = RefCell::default();

    let answer = work(&LinuxReader {
        proc: &proc,
        signals: RecordedSignals(&signals),
        files: RecordedFiles(case.files()),
        own_user: 1000,
        little_endian: true,
    });
    case.assert_returns(&json!({
        "answer": answer, "signals": *signals.borrow(), "reads": *proc.reads.borrow(),
    }));
}

pub fn recorded_processes(case: &Case, index: usize) -> Vec<ScannedProcess> {
    processes(case.argument::<Vec<RecordedProcess>>(index))
}

#[test]
fn scans_as_the_original_does() {
    each_case("linux-scan", |case| {
        on_proc(case, |reader| {
            shown_scan(&reader.scan(ScanOptions::default()).unwrap())
        });
    });
}

#[test]
fn finds_the_connections_the_original_finds() {
    each_case("linux-connections", |case| {
        let (listeners, clients) = (recorded_processes(case, 1), recorded_processes(case, 2));
        let (listeners, clients): (Vec<_>, Vec<_>) =
            (listeners.iter().collect(), clients.iter().collect());
        on_proc(case, |reader| {
            shown_connections(reader.connections(&listeners, &clients))
        });
    });
}

#[test]
fn checks_stops_and_names_as_the_original_does() {
    each_case("linux-single", |case| {
        let targets = recorded_processes(case, 1);
        on_proc(case, |reader| single_answers(reader, &targets));
    });
}

/// What the readers answer about one process at a time.
pub fn single_answers(reader: &dyn ProcessReader, targets: &[ScannedProcess]) -> Value {
    let kill_all = |strength| -> Vec<bool> {
        targets
            .iter()
            .map(|target| reader.kill(target, strength))
            .collect()
    };
    let running: Vec<Option<bool>> = targets
        .iter()
        .map(|target| reader.is_running(&target.identity()))
        .collect();
    json!({
        "running": running,
        "killed": [kill_all(KillStrength::Graceful), kill_all(KillStrength::Force)],
        "labels": shown_labels(reader.describe(&targets.iter().collect::<Vec<_>>())),
    })
}

pub fn shown_socket(row: &SocketRow) -> Value {
    let state = match row.state {
        SocketState::Listen => "listen",
        SocketState::Established => "established",
        SocketState::Other => "other",
    };
    let mut shown = json!({
        "state": state,
        "localAddress": shown_address(&row.local_address),
        "localPort": row.local_port,
        "remoteAddress": shown_address(&row.remote_address),
        "remotePort": row.remote_port,
        "ownerPids": row.owner_pids,
    });
    if let Some(inode) = &row.inode {
        shown["inode"] = json!(inode);
    }
    shown
}

/// The original writes an IPv6 address with every part, zeros included.
fn shown_address(address: &std::net::IpAddr) -> String {
    match address {
        std::net::IpAddr::V4(address) => address.to_string(),
        std::net::IpAddr::V6(address) => {
            address.segments().map(|part| format!("{part:x}")).join(":")
        }
    }
}

#[test]
fn reads_the_files_as_the_original_does() {
    each_case("find-tag-in-environ", |case| {
        case.assert_returns(&find_tag_in_environ(&case.argument::<Vec<u8>>(0)));
    });
    each_case("parse-proc-stat", |case| {
        let stat = parse_proc_stat(&case.argument::<String>(0));
        case.assert_returns(&stat.map(
            |stat| json!({ "state": stat.state, "ppid": stat.parent_pid, "startTicks": stat.start_ticks }),
        ));
    });
    each_case("address-from-proc-hex", |case| {
        let address = address_from_proc_hex(&case.argument::<String>(0), case.argument(1));
        case.assert_returns(&address.as_ref().map(shown_address));
    });
    each_case("parse-proc-net-tcp", |case| {
        let rows = parse_proc_net_tcp(&case.argument::<String>(0), case.argument(1));
        case.assert_returns(&rows.iter().map(shown_socket).collect::<Vec<_>>());
    });
}
