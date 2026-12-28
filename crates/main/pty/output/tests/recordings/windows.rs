//! The Windows reader on a made-up computer. Every handle is checked: none is used after it is closed,
//! closed twice, or left open.
#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails the test"
)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use kangentic_port_fixtures::Case;
use kangentic_pty_output::process_tag::readers::windows::{
    AddressFamily, Handle, ProcessTimes, Terminator, VisibleWindow, WindowEdges, WindowsApi,
    WindowsOrphans, WindowsProcessRow, WindowsReader, find_tag_in_windows_environment,
    parse_tcp_owner_pid_table, user_visible_window_pids, window_size,
};
use kangentic_pty_output::process_tag::scan::{ProcessIdentity, ProcessReader, ScanOptions};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::each_case;
use crate::linux::{recorded_processes, shown_socket, single_answers};
use crate::processes::{RecordedFiles, ascending, shown_scan, step_name};

const OWN_PID: u32 = 5;

#[derive(Deserialize)]
struct Region {
    bytes: Vec<u8>,
    size: Option<usize>,
}

#[derive(Deserialize)]
struct WindowArea {
    width: i32,
    height: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MadeProcess {
    pid: u32,
    ppid: u32,
    image: String,
    session: Option<u32>,
    opens: u32,
    creation: Option<String>,
    exit: Option<String>,
    exit_code: Option<u32>,
    token: Option<Vec<u8>>,
    is_wow64: bool,
    information: HashMap<i32, Vec<u8>>,
    memory: HashMap<u64, Region>,
    commit: Option<u64>,
    windows: Vec<WindowArea>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Computer {
    processes: Vec<MadeProcess>,
    own_session: Option<u32>,
    own_token: Option<Vec<u8>>,
    long_paths: HashMap<String, String>,
    tables: HashMap<u32, Vec<u8>>,
    growths: i32,
    table_status: Option<u32>,
    empty_listings: i32,
}

struct FakeWindows {
    computer: Computer,
    calls: RefCell<Vec<String>>,
    /// The process behind each handle, until it is closed.
    handles: RefCell<Vec<Option<u32>>>,
    listings: Cell<i32>,
    tables_read: Cell<i32>,
    now_ms: Cell<i64>,
}

impl FakeWindows {
    fn note(&self, call: String) {
        self.calls.borrow_mut().push(call);
    }

    fn process(&self, pid: u32) -> Option<&MadeProcess> {
        self.computer
            .processes
            .iter()
            .find(|process| process.pid == pid)
    }

    fn opened(&self, handle: Handle) -> &MadeProcess {
        let index = usize::try_from(handle.0).unwrap();
        let pid = self.handles.borrow()[index];
        assert!(pid.is_some(), "a closed handle was used");
        self.process(pid.unwrap()).unwrap()
    }
}

impl WindowsApi for &FakeWindows {
    fn own_pid(&self) -> u32 {
        OWN_PID
    }

    fn now_ms(&self) -> i64 {
        self.now_ms.get()
    }

    fn list_processes(&self) -> Vec<WindowsProcessRow> {
        self.note("list".to_owned());
        self.listings.set(self.listings.get() + 1);
        if self.listings.get() <= self.computer.empty_listings {
            return Vec::new();
        }
        let rows = self
            .computer
            .processes
            .iter()
            .map(|process| WindowsProcessRow {
                pid: process.pid,
                parent_pid: process.ppid,
                image: process.image.clone(),
            });
        rows.collect()
    }

    fn session_of(&self, pid: u32) -> Option<u32> {
        if pid == OWN_PID {
            return self.computer.own_session;
        }
        self.process(pid)?.session
    }

    fn open_process(&self, access: u32, pid: u32) -> Option<Handle> {
        self.note(format!("open {pid} {access}"));
        self.process(pid)
            .filter(|process| process.opens & access == access)?;
        let mut handles = self.handles.borrow_mut();
        handles.push(Some(pid));
        Some(Handle(isize::try_from(handles.len() - 1).unwrap()))
    }

    fn close(&self, handle: Handle) {
        let pid = self.opened(handle).pid;
        self.note(format!("close {pid}"));
        self.handles.borrow_mut()[usize::try_from(handle.0).unwrap()] = None;
    }

    fn process_times(&self, process: Handle) -> Option<ProcessTimes> {
        let process = self.opened(process);
        let ticks = |text: &Option<String>| text.as_ref().map(|text| text.parse().unwrap());
        Some(ProcessTimes {
            creation: ticks(&process.creation)?,
            exit: ticks(&process.exit).unwrap_or_default(),
        })
    }

    fn exit_code(&self, process: Handle) -> Option<u32> {
        self.opened(process).exit_code
    }

    fn token_user(&self, process: Option<Handle>) -> Option<Vec<u8>> {
        match process {
            Some(process) => self.opened(process).token.clone(),
            None => self.computer.own_token.clone(),
        }
    }

    fn is_wow64(&self, process: Handle) -> bool {
        self.opened(process).is_wow64
    }

    fn query_information(&self, process: Handle, class: i32, buffer: &mut [u8]) -> bool {
        let process = self.opened(process);
        self.note(format!("query {} {class}", process.pid));
        let information = process.information.get(&class);
        information.is_some_and(|information| {
            buffer.copy_from_slice(information);
            true
        })
    }

    fn read_memory(&self, process: Handle, address: u64, buffer: &mut [u8]) -> bool {
        let process = self.opened(process);
        self.note(format!("read {} {address} {}", process.pid, buffer.len()));
        let Some(region) = process.memory.get(&address) else {
            return false;
        };
        if region.size.unwrap_or(region.bytes.len()) < buffer.len() {
            return false;
        }
        for (target, byte) in buffer.iter_mut().zip(&region.bytes) {
            *target = *byte;
        }
        true
    }

    fn private_usage(&self, process: Handle) -> Option<u64> {
        let process = self.opened(process);
        self.note(format!("memory of {}", process.pid));
        process.commit
    }

    fn long_path(&self, path: &str) -> Option<String> {
        self.note(format!("long path of {path}"));
        self.computer.long_paths.get(path).cloned()
    }

    fn visible_windows(&self) -> Vec<VisibleWindow> {
        self.note("windows".to_owned());
        let processes = self.computer.processes.iter();
        let windows = processes.flat_map(|process| {
            process.windows.iter().map(|area| VisibleWindow {
                pid: process.pid,
                width: area.width,
                height: area.height,
            })
        });
        windows.collect()
    }

    fn tcp_table(&self, family: AddressFamily, table: &mut [u8], size: &mut u32) -> u32 {
        let family = family as u32;
        self.note(format!("table {family} {}", table.len()));
        assert_eq!(usize::try_from(*size), Ok(table.len()));
        if let Some(status) = self.computer.table_status {
            return status;
        }
        self.tables_read.set(self.tables_read.get() + 1);
        if self.tables_read.get() <= self.computer.growths {
            *size += 1000;
            return 122;
        }
        let rows = &self.computer.tables[&family];
        table[..rows.len()].copy_from_slice(rows);
        0
    }
}

impl Terminator for &FakeWindows {
    fn terminate(&self, _: u32, process: Handle) -> bool {
        let pid = self.opened(process).pid;
        self.note(format!("end {pid}"));
        !pid.is_multiple_of(5)
    }
}

fn on_computer(case: &Case, work: impl Fn(&FakeWindows) -> Value) {
    let windows = FakeWindows {
        computer: case.argument(0),
        calls: RefCell::default(),
        handles: RefCell::default(),
        listings: Cell::default(),
        tables_read: Cell::default(),
        now_ms: Cell::default(),
    };
    let answer = work(&windows);
    assert!(
        windows.handles.borrow().iter().all(Option::is_none),
        "a handle was left open"
    );
    case.assert_returns(&json!({ "answer": answer, "calls": *windows.calls.borrow() }));
}

fn on_reader(case: &Case, work: impl Fn(&dyn ProcessReader, &FakeWindows) -> Value) {
    on_computer(case, |windows| {
        let reader = WindowsReader::new(windows, windows, RecordedFiles(case.files()));
        work(&reader, windows)
    });
}

#[test]
fn scans_as_the_original_does() {
    each_case("windows-scan", |case| {
        let options = ScanOptions {
            read_commit: case.argument(1),
        };
        on_reader(case, |reader, _| match reader.scan(options) {
            Ok(scan) => shown_scan(&scan),
            Err(error) => {
                json!({ "failed": error.step.map(step_name), "message": error.to_string() })
            }
        });
    });
}

#[test]
fn finds_the_connections_the_original_finds() {
    each_case("windows-connections", |case| {
        let (listeners, clients) = (recorded_processes(case, 1), recorded_processes(case, 2));
        let (listeners, clients): (Vec<_>, Vec<_>) =
            (listeners.iter().collect(), clients.iter().collect());
        on_reader(case, |reader, _| {
            match reader.connections(&listeners, &clients) {
                Ok(read) => json!(read),
                Err(error) => {
                    json!({ "failed": error.step.map(step_name), "message": error.to_string() })
                }
            }
        });
    });
}

#[test]
fn checks_stops_and_names_as_the_original_does() {
    each_case("windows-single", |case| {
        let targets = recorded_processes(case, 1);
        on_reader(case, |reader, _| single_answers(reader, &targets));
    });
}

/// The start the recorder gives a made-up process.
fn creation_of(pid: u32) -> String {
    (134_000_000_000_000_000 + u64::from(pid) * 12_345_678).to_string()
}

#[test]
fn keeps_a_listing_as_long_as_the_original_does() {
    #[derive(Deserialize)]
    struct Check {
        pid: u32,
        at: i64,
    }
    each_case("windows-running-checks", |case| {
        let checks: Vec<Check> = case.argument(1);
        on_computer(case, |windows| {
            let reader = WindowsReader::new(windows, windows, RecordedFiles(case.files()));
            let answers = checks.iter().map(|check| {
                windows.now_ms.set(check.at);
                reader.is_running(&ProcessIdentity {
                    pid: check.pid,
                    start_key: creation_of(check.pid),
                })
            });
            json!(answers.collect::<Vec<_>>())
        });
    });
}

#[test]
fn handles_orphans_as_the_original_does() {
    each_case("windows-orphans", |case| {
        let pids: Vec<u32> = case.argument(1);
        on_computer(case, |windows| {
            let orphans = match WindowsOrphans::new(windows, windows) {
                Ok(orphans) => orphans,
                Err(error) => return json!({ "failed": null, "message": error.to_string() }),
            };
            let rows = orphans.list_processes();
            let rows: Vec<_> = rows
                .iter()
                .map(|row| json!([row.pid, row.parent_pid, row.image]))
                .collect();
            let identities: Vec<_> = pids
                .iter()
                .map(|pid| orphans.identity_of(*pid))
                .map(|start| {
                    start.map(
                        |start| json!({ "startKey": start.start_key, "startedAtMs": start.started_at_ms }),
                    )
                })
                .collect();
            let ended: Vec<bool> = pids
                .iter()
                .enumerate()
                .map(|(index, &pid)| {
                    let start_key = match index % 4 {
                        2 => String::new(),
                        3 => "1".to_owned(),
                        _ => creation_of(pid),
                    };
                    orphans.terminate(&ProcessIdentity { pid, start_key })
                })
                .collect();
            let pins: Vec<_> = pids
                .iter()
                .map(|pid| {
                    let pin = orphans.pin_root(*pid, case.argument(2))?;
                    Some(json!({ "startedAtMs": pin.started_at_ms, "exitedAtMs": pin.exited_at_ms() }))
                })
                .collect();
            json!({ "rows": rows, "identities": identities, "ended": ended, "pins": pins })
        });
    });
}

#[test]
fn reads_the_records_as_the_original_does() {
    each_case("find-tag-in-windows-environment", |case| {
        case.assert_returns(&find_tag_in_windows_environment(
            &case.argument::<Vec<u8>>(0),
        ));
    });
    each_case("parse-tcp-owner-pid-table", |case| {
        let family = match case.argument::<String>(1).as_str() {
            "ipv4" => AddressFamily::Ipv4,
            _ => AddressFamily::Ipv6,
        };
        let rows = parse_tcp_owner_pid_table(&case.argument::<Vec<u8>>(0), family);
        case.assert_returns(&rows.iter().map(shown_socket).collect::<Vec<_>>());
    });
}

#[test]
fn sizes_windows_as_the_original_does() {
    each_case("window-size", |case| {
        let edges: HashMap<String, i32> = case.argument(1);
        let edges = WindowEdges {
            left: edges["left"],
            top: edges["top"],
            right: edges["right"],
            bottom: edges["bottom"],
        };
        let (width, height) = window_size(case.argument::<bool>(0).then_some(edges));
        case.assert_returns(&json!({ "width": width, "height": height }));
    });
    each_case("user-visible-window-pids", |case| {
        let windows: Vec<HashMap<String, i32>> = case.argument(0);
        let windows: Vec<VisibleWindow> = windows
            .iter()
            .map(|window| VisibleWindow {
                pid: window["pid"].cast_unsigned(),
                width: window["width"],
                height: window["height"],
            })
            .collect();
        case.assert_returns(&ascending(&user_visible_window_pids(&windows)));
    });
}
