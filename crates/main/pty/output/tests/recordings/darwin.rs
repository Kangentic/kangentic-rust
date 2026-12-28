//! The macOS reader on a made-up kernel.

use std::cell::RefCell;
use std::collections::HashMap;

use kangentic_port_fixtures::Case;
use kangentic_pty_output::process_tag::connections::{SocketRow, SocketState};
use kangentic_pty_output::process_tag::readers::darwin::{
    DarwinKernel, DarwinProcessRow, DarwinReader, arguments_of, is_top_level_app, parse_bsd_info,
    parse_current_directory, parse_short_bsd_info, parse_socket_info, parse_window_owners,
    summarize_arguments,
};
use kangentic_pty_output::process_tag::scan::{
    ProcessReader, ScanOptions, ToolFailureCause, ToolRunner,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::each_case;
use super::linux::{RecordedSignals, recorded_processes, shown_socket, single_answers};
use super::processes::{RecordedFiles, ascending, shown_scan, step_name};

#[derive(Deserialize)]
#[serde(untagged)]
enum Pids {
    Listed(Vec<u32>),
    Failure { failed: String },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ToolRun {
    Output { output: String },
    Failure { cause: ToolFailureCause },
}

#[derive(Deserialize)]
struct RecordedRow {
    pid: u32,
    ppid: u32,
    uid: u32,
    #[serde(rename = "startKey")]
    start_key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedSocket {
    state: String,
    local_address: std::net::IpAddr,
    local_port: u16,
    remote_address: std::net::IpAddr,
    remote_port: u16,
    owner_pids: Vec<u32>,
}

impl From<&RecordedSocket> for SocketRow {
    fn from(recorded: &RecordedSocket) -> Self {
        Self {
            state: match recorded.state.as_str() {
                "listen" => SocketState::Listen,
                "established" => SocketState::Established,
                _ => SocketState::Other,
            },
            local_address: recorded.local_address,
            local_port: recorded.local_port,
            remote_address: recorded.remote_address,
            remote_port: recorded.remote_port,
            owner_pids: recorded.owner_pids.clone(),
            inode: None,
        }
    }
}

#[derive(Deserialize)]
struct RecordedMac {
    pids: Pids,
    rows: HashMap<u32, RecordedRow>,
    folders: HashMap<u32, String>,
    arguments: HashMap<u32, Vec<u8>>,
    sockets: HashMap<u32, Vec<RecordedSocket>>,
    windows: Vec<ToolRun>,
}

struct Mac<'a> {
    recorded: &'a RecordedMac,
    calls: &'a RefCell<Vec<String>>,
}

impl Mac<'_> {
    fn note(&self, call: String) {
        self.calls.borrow_mut().push(call);
    }
}

impl DarwinKernel for Mac<'_> {
    fn list_pids(&self) -> Result<Vec<u32>, String> {
        self.note("list".to_owned());
        match &self.recorded.pids {
            Pids::Listed(pids) => Ok(pids.clone()),
            Pids::Failure { failed } => Err(failed.clone()),
        }
    }

    fn process_row(&self, pid: u32) -> Option<DarwinProcessRow> {
        self.note(format!("row {pid}"));
        let row = self.recorded.rows.get(&pid)?;
        Some(DarwinProcessRow {
            pid: row.pid,
            parent_pid: row.ppid,
            user: row.uid,
            start_key: row.start_key.clone(),
        })
    }

    fn working_directory(&self, pid: u32) -> Option<String> {
        self.note(format!("folder {pid}"));
        self.recorded.folders.get(&pid).cloned()
    }

    fn arguments_record(&self, pid: u32) -> Option<Vec<u8>> {
        self.note(format!("arguments {pid}"));
        self.recorded.arguments.get(&pid).cloned()
    }

    fn tcp_sockets(&self, pid: u32) -> Option<Vec<SocketRow>> {
        self.note(format!("sockets {pid}"));
        let sockets = self.recorded.sockets.get(&pid)?;
        Some(sockets.iter().map(SocketRow::from).collect())
    }
}

impl ToolRunner for Mac<'_> {
    fn run(
        &self,
        program: &str,
        arguments: &[&str],
        timeout_ms: u64,
    ) -> Result<String, ToolFailureCause> {
        let is_run = |call: &&String| call.starts_with(program);
        let runs = self.calls.borrow().iter().filter(is_run).count();
        self.note(format!("{program} {} {timeout_ms}", arguments.join(" ")));
        match &self.recorded.windows[runs.min(self.recorded.windows.len() - 1)] {
            ToolRun::Output { output } => Ok(output.clone()),
            ToolRun::Failure { cause } => Err(*cause),
        }
    }
}

fn on_mac(case: &Case, work: impl Fn(&dyn ProcessReader) -> Value) {
    let recorded: RecordedMac = case.argument(0);
    let calls = RefCell::default();
    let mac = || Mac {
        recorded: &recorded,
        calls: &calls,
    };
    let answer = work(&DarwinReader {
        kernel: mac(),
        tools: mac(),
        signals: RecordedSignals(&calls),
        files: RecordedFiles(case.files()),
        own_user: 501,
    });
    case.assert_returns(&json!({ "answer": answer, "calls": *calls.borrow() }));
}

#[test]
fn scans_as_the_original_does() {
    each_case("darwin-scan", |case| {
        on_mac(case, |reader| match reader.scan(ScanOptions::default()) {
            Ok(scan) => shown_scan(&scan),
            Err(error) => json!({
                "failed": error.step.map(step_name),
                "cause": error.cause,
                "message": error.to_string(),
            }),
        });
    });
}

#[test]
fn finds_the_connections_the_original_finds() {
    each_case("darwin-connections", |case| {
        let (listeners, clients) = (recorded_processes(case, 1), recorded_processes(case, 2));
        let (listeners, clients): (Vec<_>, Vec<_>) =
            (listeners.iter().collect(), clients.iter().collect());
        on_mac(case, |reader| {
            json!(reader.connections(&listeners, &clients).ok())
        });
    });
}

#[test]
fn checks_stops_and_names_as_the_original_does() {
    each_case("darwin-single", |case| {
        let targets = recorded_processes(case, 1);
        on_mac(case, |reader| single_answers(reader, &targets));
    });
}

#[test]
fn reads_the_kernels_records_as_the_original_does() {
    let record = |case: &Case| case.argument::<Vec<u8>>(0);
    let shown_row = |row: Option<DarwinProcessRow>| {
        row.map(|row| {
            json!({ "pid": row.pid, "ppid": row.parent_pid, "uid": row.user, "startKey": row.start_key })
        })
    };
    each_case("summarize-proc-args", |case| {
        let summary = summarize_arguments(&record(case));
        case.assert_returns(&summary.map(|summary| {
            json!({
                "executablePath": summary.executable_path,
                "tagValue": summary.tag,
                "environmentWithheld": summary.environment_withheld,
            })
        }));
    });
    each_case("arguments-from-proc-args", |case| {
        let arguments = arguments_of(&record(case));
        case.assert_returns(
            &arguments.map(|(path, argv)| json!({ "executablePath": path, "argv": argv })),
        );
    });
    each_case("parse-bsd-info", |case| {
        case.assert_returns(&shown_row(parse_bsd_info(&record(case))));
    });
    each_case("parse-short-bsd-info", |case| {
        case.assert_returns(&shown_row(parse_short_bsd_info(&record(case))));
    });
    each_case("parse-current-directory", |case| {
        case.assert_returns(&parse_current_directory(&record(case)));
    });
    each_case("parse-socket-fd-info", |case| {
        let row = parse_socket_info(&record(case), case.argument(1));
        case.assert_returns(&row.as_ref().map(shown_socket));
    });
}

#[test]
fn tells_an_app_as_the_original_does() {
    each_case("parse-lsappinfo-ui-pids", |case| {
        case.assert_returns(&ascending(&parse_window_owners(
            &case.argument::<String>(0),
        )));
    });
    each_case("is-top-level-app-executable", |case| {
        case.assert_returns(&is_top_level_app(&case.argument::<String>(0)));
    });
}
