//! Reads the processes of a Mac from its kernel, and the windows from `lsappinfo`.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::LazyLock;

use regex::Regex;

use super::{Signals, bytes_at, has_task_tag, port_at, u32_at, u64_at};
use crate::process_tag::connections::{
    SocketRow, SocketState, address_from_v6, connections_to_listeners, listening_pids_of,
    pair_local_connections,
};
use crate::process_tag::label::{is_file_from, label_process};
use crate::process_tag::paths::{Files, Platform};
use crate::process_tag::plan::LAUNCHD_PID;
use crate::process_tag::scan::{
    KillStrength, LocalConnectionRead, ProcessIdentity, ProcessReader, ProcessRole, ProcessScan,
    ReaderError, ScanOptions, ScanStep, ScannedProcess, ToolRunner, seeds_and_descendants,
};
use crate::process_tag::tag::TASK_PROCESS_TAG_ENV;
use crate::text::pattern;

const LSAPPINFO: &str = "/usr/bin/lsappinfo";
const LSAPPINFO_TIMEOUT_MS: u64 = 5000;
const LSAPPINFO_RETRY_TIMEOUT_MS: u64 = 2000;

pub(super) const BSD_INFO_BYTES: usize = 136;
pub(super) const SHORT_BSD_INFO_BYTES: usize = 64;
const DIRECTORY_OFFSET: usize = 152;
const MAX_PATH_BYTES: usize = 1024;

/// Where `struct socket_fdinfo` keeps what is read of a TCP socket.
const SOCKET_KIND_OFFSET: usize = 24 + 232;
const SOCKET_OFFSET: usize = 24 + 240;
const REMOTE_PORT_OFFSET: usize = SOCKET_OFFSET;
const LOCAL_PORT_OFFSET: usize = SOCKET_OFFSET + 4;
const FAMILY_OFFSET: usize = SOCKET_OFFSET + 24;
const REMOTE_ADDRESS_OFFSET: usize = SOCKET_OFFSET + 32;
const LOCAL_ADDRESS_OFFSET: usize = SOCKET_OFFSET + 48;
const TCP_STATE_OFFSET: usize = SOCKET_OFFSET + 80;
const KIND_TCP: u32 = 2;
const FAMILY_IPV4: u8 = 1;
const TCP_LISTEN: u32 = 1;
const TCP_ESTABLISHED: u32 = 4;

/// The names of the strings the kernel puts after a program's environment.
const APPLE_STRING_KEYS: [&[u8]; 18] = [
    b"ptr_munge",
    b"main_stack",
    b"executable_file",
    b"dyld_file",
    b"executable_cdhash",
    b"executable_boothash",
    b"th_port",
    b"security_config",
    b"ptrauth_disabled",
    b"executable_path",
    b"stack_guard",
    b"malloc_entropy",
    b"arm64e_abi",
    b"has_sec_transition",
    b"dyld_flags",
    b"subsystem_root_path",
    b"vm_force_4k_pages",
    b"pfz",
];

static TOP_LEVEL_APP: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(?:/System)?(?:/Users/[^/]+)?/Applications/(?:[^/]+/)?[^/]+\.app/Contents/MacOS/[^/]+$",
    )
});
static WINDOW_OWNER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"pid = ([0-9]+) type="(?:Foreground|UIElement)""#));

/// What the arguments of a process say, without its environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentsSummary {
    pub executable_path: String,
    pub tag: Option<String>,
    /// There is no environment to read: macOS hides that of Apple's own programs.
    pub environment_withheld: bool,
}

/// One process as the kernel lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DarwinProcessRow {
    pub pid: u32,
    pub parent_pid: u32,
    pub user: u32,
    /// Empty for another user's process, whose start the kernel keeps back.
    pub start_key: String,
}

/// What the kernel of a Mac answers.
pub trait DarwinKernel {
    /// # Errors
    /// The kernel gave no list.
    fn list_pids(&self) -> Result<Vec<u32>, String>;

    fn process_row(&self, pid: u32) -> Option<DarwinProcessRow>;

    fn working_directory(&self, pid: u32) -> Option<String>;

    /// The `KERN_PROCARGS2` record: the arguments and the environment of the user's own process.
    fn arguments_record(&self, pid: u32) -> Option<Vec<u8>>;

    fn tcp_sockets(&self, pid: u32) -> Option<Vec<SocketRow>>;
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| char::from(*byte)).collect()
}

fn argument_count(record: &[u8]) -> Option<usize> {
    let count = bytes_at(record, 0).map(i32::from_le_bytes)?;
    Some(usize::try_from(count).unwrap_or_default())
}

/// Finds the tag in a `KERN_PROCARGS2` record: a count, the program's path, that many arguments, the
/// environment, and the kernel's own strings.
///
/// A process that gave itself a title wrote over its arguments, and leaves fewer than the count says. So
/// the tag is looked for from the first string after the path.
#[must_use]
pub fn summarize_arguments(record: &[u8]) -> Option<ArgumentsSummary> {
    let argument_count = argument_count(record)?;
    let strings: Vec<&[u8]> = record[4..]
        .split(|byte| *byte == 0)
        .filter(|text| !text.is_empty())
        .collect();
    let executable_path = latin1(strings.first()?);
    let is_apple_string = |text: &&[u8]| {
        let name_end = text.iter().position(|byte| *byte == b'=');
        name_end.is_some_and(|end| APPLE_STRING_KEYS.contains(&&text[..end]))
    };
    let first_environment = 1 + argument_count;
    let apple_start = strings
        .iter()
        .skip(first_environment)
        .position(is_apple_string)
        .map_or(strings.len(), |index| first_environment + index);
    let tag = strings[1..apple_start].iter().find_map(|text| {
        text.strip_prefix(TASK_PROCESS_TAG_ENV.as_bytes())?
            .strip_prefix(b"=")
    });
    Some(ArgumentsSummary {
        executable_path,
        tag: tag.map(latin1),
        environment_withheld: tag.is_none() && apple_start <= first_environment,
    })
}

/// The program's path and its arguments, and never the environment that follows them.
#[must_use]
pub fn arguments_of(record: &[u8]) -> Option<(String, Vec<String>)> {
    let argument_count = argument_count(record)?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let strings = &record[4..];
    let path_end = strings.iter().position(|byte| *byte == 0)?;
    if path_end == 0 {
        return None;
    }
    let after_path = &strings[path_end..];
    let padding = after_path.iter().take_while(|byte| **byte == 0).count();
    let mut rest = &after_path[padding..];
    let mut arguments = Vec::new();
    while arguments.len() < argument_count && !rest.is_empty() {
        let end = rest.iter().position(|byte| *byte == 0);
        arguments.push(text(&rest[..end.unwrap_or(rest.len())]));
        rest = end.map_or(&[], |end| &rest[end + 1..]);
    }
    Some((text(&strings[..path_end]), arguments))
}

/// Reads a `struct proc_bsdinfo`.
#[must_use]
pub fn parse_bsd_info(record: &[u8]) -> Option<DarwinProcessRow> {
    let (seconds, microseconds) = (u64_at(record, 120)?, u64_at(record, 128)?);
    Some(DarwinProcessRow {
        pid: u32_at(record, 12)?,
        parent_pid: u32_at(record, 16)?,
        user: u32_at(record, 20)?,
        start_key: format!("{seconds}.{microseconds:06}"),
    })
}

/// Reads a `struct proc_bsdshortinfo`, which the kernel gives for anybody's process.
#[must_use]
pub fn parse_short_bsd_info(record: &[u8]) -> Option<DarwinProcessRow> {
    if record.len() < SHORT_BSD_INFO_BYTES {
        return None;
    }
    Some(DarwinProcessRow {
        pid: u32_at(record, 0)?,
        parent_pid: u32_at(record, 4)?,
        user: u32_at(record, 36)?,
        start_key: String::new(),
    })
}

/// Reads the working directory out of a `struct proc_vnodepathinfo`.
#[must_use]
pub fn parse_current_directory(record: &[u8]) -> Option<String> {
    let path = record.get(DIRECTORY_OFFSET..)?;
    let path = &path[..path.len().min(MAX_PATH_BYTES)];
    let end = path
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(path.len());
    (end > 0).then(|| String::from_utf8_lossy(&path[..end]).into_owned())
}

/// Reads a `struct socket_fdinfo`, when it is a TCP socket.
#[must_use]
pub fn parse_socket_info(record: &[u8], pid: u32) -> Option<SocketRow> {
    let state = u32_at(record, TCP_STATE_OFFSET)?;
    if u32_at(record, SOCKET_KIND_OFFSET)? != KIND_TCP {
        return None;
    }
    let is_ipv4 = record[FAMILY_OFFSET] & FAMILY_IPV4 != 0;
    let address = |offset| {
        if is_ipv4 {
            bytes_at::<4>(record, offset + 12).map(IpAddr::from)
        } else {
            bytes_at(record, offset).map(address_from_v6)
        }
    };
    Some(SocketRow {
        state: match state {
            TCP_LISTEN => SocketState::Listen,
            TCP_ESTABLISHED => SocketState::Established,
            _ => SocketState::Other,
        },
        local_address: address(LOCAL_ADDRESS_OFFSET)?,
        local_port: port_at(record, LOCAL_PORT_OFFSET)?,
        remote_address: address(REMOTE_ADDRESS_OFFSET)?,
        remote_port: port_at(record, REMOTE_PORT_OFFSET)?,
        owner_pids: vec![pid],
        inode: None,
    })
}

/// The processes `lsappinfo list` names as apps with a window or a menu bar icon.
#[must_use]
pub fn parse_window_owners(output: &str) -> HashSet<u32> {
    let owners = WINDOW_OWNER.captures_iter(output);
    owners.filter_map(|found| found[1].parse().ok()).collect()
}

/// An app the user installed, and not a program inside one.
#[must_use]
pub fn is_top_level_app(executable_path: &str) -> bool {
    TOP_LEVEL_APP.is_match(executable_path)
}

/// Finds a task's processes on macOS.
#[derive(Debug)]
pub struct DarwinReader<Kernel, Tools, Signal, Disk> {
    pub kernel: Kernel,
    pub tools: Tools,
    pub signals: Signal,
    pub files: Disk,
    /// The user this program runs as.
    pub own_user: u32,
}

impl<Kernel: DarwinKernel, Tools: ToolRunner, Signal: Signals, Disk: Files>
    DarwinReader<Kernel, Tools, Signal, Disk>
{
    /// The kernel's row for a process, when it is still the one that was scanned. An empty key is another
    /// user's process, which nothing here reads or stops.
    fn is_same(&self, pid: u32, start_key: &str) -> bool {
        let is_same = |row: DarwinProcessRow| row.pid == pid && row.start_key == start_key;
        !start_key.is_empty() && self.kernel.process_row(pid).is_some_and(is_same)
    }

    fn window_owners(&self) -> Result<HashSet<u32>, ReaderError> {
        let list = |timeout_ms| self.tools.run(LSAPPINFO, &["list"], timeout_ms);
        list(LSAPPINFO_TIMEOUT_MS)
            .or_else(|_| list(LSAPPINFO_RETRY_TIMEOUT_MS))
            .map(|output| parse_window_owners(&output))
            .map_err(|cause| {
                let message = format!("lsappinfo list did not run: {}", cause.as_str());
                ReaderError::at(ScanStep::WindowList, Some(cause), message)
            })
    }

    fn label(&self, target: &ScannedProcess) -> Option<String> {
        if !self.is_same(target.pid, &target.start_key) {
            return None;
        }
        let (program, arguments) = arguments_of(&self.kernel.arguments_record(target.pid)?)?;
        let folder = target.working_directory.as_deref();
        Some(label_process(Some(&program), &arguments, |candidate| {
            is_file_from(folder, candidate, Platform::MacOs, &self.files)
        }))
    }
}

/// The scanned processes whose sockets were read, and the sockets.
#[derive(Default)]
struct ReadSockets {
    rows: Vec<SocketRow>,
    walked: HashSet<u32>,
}

impl ReadSockets {
    /// Adds the sockets of a process, and gives the ones it added.
    fn read(&mut self, kernel: &impl DarwinKernel, scanned: &ScannedProcess) -> &[SocketRow] {
        let before = self.rows.len();
        if !scanned.start_key.is_empty() && self.walked.insert(scanned.pid) {
            self.rows
                .extend(kernel.tcp_sockets(scanned.pid).unwrap_or_default());
        }
        &self.rows[before..]
    }
}

impl<Kernel: DarwinKernel, Tools: ToolRunner, Signal: Signals, Disk: Files> ProcessReader
    for DarwinReader<Kernel, Tools, Signal, Disk>
{
    fn scan(&self, _options: ScanOptions) -> Result<ProcessScan, ReaderError> {
        let pids = self
            .kernel
            .list_pids()
            .map_err(|message| ReaderError::at(ScanStep::ProcessList, None, message))?;
        let mut scan = ProcessScan::default();
        let mut programs = HashMap::new();
        for pid in pids {
            let Some(row) = self.kernel.process_row(pid).filter(|row| row.pid == pid) else {
                continue;
            };
            let mut scanned = ScannedProcess {
                pid,
                parent_pid: row.parent_pid,
                start_key: row.start_key,
                ..ScannedProcess::default()
            };
            if row.user == self.own_user && pid > LAUNCHD_PID {
                let record = self.kernel.arguments_record(pid);
                match record.and_then(|record| summarize_arguments(&record)) {
                    Some(summary) => {
                        programs.insert(pid, summary.executable_path);
                        scanned.tag = summary.tag;
                        scanned.environment_withheld = summary.environment_withheld;
                        scan.unreadable_count += u32::from(summary.environment_withheld);
                    }
                    None => scanned.environment_unreadable = true,
                }
            }
            scan.processes.push(scanned);
        }

        // An Apple program hides its tag, so one that lost its parent may be a task's.
        let relevant = seeds_and_descendants(&scan.processes, |scanned| {
            has_task_tag(scanned)
                || (scanned.environment_withheld && scanned.parent_pid == LAUNCHD_PID)
        });
        if relevant.is_empty() {
            return Ok(scan);
        }
        let window_owners = self.window_owners()?;
        for index in relevant {
            let scanned = &mut scan.processes[index];
            scanned.working_directory = self.kernel.working_directory(scanned.pid);
            let program = programs.get(&scanned.pid).map_or("", String::as_str);
            scanned.role = if program.rsplit('/').next() == Some("tmux") {
                Some(ProcessRole::Multiplexer)
            } else if window_owners.contains(&scanned.pid) || is_top_level_app(program) {
                Some(ProcessRole::VisibleApp)
            } else {
                None
            };
        }
        Ok(scan)
    }

    fn kill(&self, target: &ScannedProcess, strength: KillStrength) -> bool {
        let is_same = || self.is_same(target.pid, &target.start_key);
        is_same() && self.signals.send(target.pid, strength, &is_same)
    }

    fn describe(&self, targets: &[&ScannedProcess]) -> HashMap<u32, String> {
        let labels = targets.iter();
        labels
            .filter_map(|target| Some((target.pid, self.label(target)?)))
            .collect()
    }

    fn is_running(&self, target: &ProcessIdentity) -> Option<bool> {
        if target.start_key.is_empty() {
            return None;
        }
        match self.kernel.process_row(target.pid) {
            Some(row) if row.pid == target.pid => Some(row.start_key == target.start_key),
            _ => {
                let pids = self.kernel.list_pids().ok()?;
                (!pids.contains(&target.pid)).then_some(false)
            }
        }
    }

    fn connections(
        &self,
        listeners: &[&ScannedProcess],
        clients: &[&ScannedProcess],
    ) -> Result<LocalConnectionRead, ReaderError> {
        let mut sockets = ReadSockets::default();
        for listener in listeners {
            sockets.read(&self.kernel, listener);
        }
        let listener_pids: HashSet<u32> = listeners.iter().map(|scanned| scanned.pid).collect();
        let listening_pids = listening_pids_of(&sockets.rows, &listener_pids);
        let found = connections_to_listeners(&sockets.rows, &listener_pids);
        if found.is_empty() {
            return Ok(LocalConnectionRead {
                pairs: Vec::new(),
                listening_pids,
            });
        }
        // Clients are read only until each connection has its other end.
        let without_peer = found.iter().filter(|connection| connection.peer.is_none());
        let mut missing: HashSet<(IpAddr, u16)> = without_peer
            .map(|connection| {
                (
                    connection.server.remote_address,
                    connection.server.remote_port,
                )
            })
            .collect();
        for client in clients {
            if missing.is_empty() {
                break;
            }
            for row in sockets.read(&self.kernel, client) {
                missing.remove(&(row.local_address, row.local_port));
            }
        }
        let client_pids = clients.iter().map(|scanned| scanned.pid).collect();
        Ok(LocalConnectionRead {
            pairs: pair_local_connections(&sockets.rows, &listener_pids, &client_pids),
            listening_pids,
        })
    }
}
