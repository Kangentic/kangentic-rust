//! Reads the processes of a Linux computer out of `/proc`.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::LazyLock;

use indexmap::IndexSet;
use kangentic_shared_domain::js::{is_digits, is_space, trim};
use regex::Regex;

use super::{Signals, has_task_tag};
use crate::process_tag::connections::{
    SocketRow, SocketState, address_from_v6, connections_to_listeners, listening_pids_of,
    pair_local_connections,
};
use crate::process_tag::label::{is_file_from, label_process};
use crate::process_tag::paths::{Files, Platform};
use crate::process_tag::scan::{
    KillStrength, LocalConnectionRead, ProcessIdentity, ProcessReader, ProcessRole, ProcessScan,
    ReaderError, ScanOptions, ScanStep, ScannedProcess, seeds_and_descendants,
};
use crate::process_tag::tag::TASK_PROCESS_TAG_ENV;
use crate::text::pattern;

/// How many clients' open files are read before looking whether every connection has its other end.
const CLIENT_BATCH: usize = 16;
const STATE_LISTEN: &str = "0A";
const STATE_ESTABLISHED: &str = "01";
/// What Linux adds to a link whose target is gone.
const DELETED_SUFFIX: &str = " (deleted)";

/// A program that loaded one of these draws windows.
static GUI_LIBRARY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"/lib(?:X11\.so|xcb\.so|wayland-client\.so|gtk-[34]|Qt[56]Gui)"));
static OWN_USER: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^Uid:\s+([0-9]+)"));

/// Why something under `/proc` could not be read, in Node's words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProcError {
    /// `ENOENT`
    #[error("ENOENT: no such file or directory")]
    Missing,
    /// `ESRCH`: the process ended between the open and the read.
    #[error("ESRCH: no such process")]
    Ended,
    #[error("{0}")]
    Other(String),
}

/// `/proc`. Every path is relative to it.
pub trait ProcFiles {
    /// The names in a folder, sorted by their bytes as Node gives them. So 1000 comes before 999, and the
    /// processes are scanned, stopped and reported in that order.
    ///
    /// # Errors
    /// The folder could not be listed.
    fn list(&self, folder: &str) -> Result<Vec<String>, ProcError>;

    /// # Errors
    /// The file could not be read.
    fn read(&self, file: &str) -> Result<Vec<u8>, ProcError>;

    /// Where a link points.
    ///
    /// # Errors
    /// The link could not be read.
    fn link(&self, file: &str) -> Result<String, ProcError>;
}

/// What `/proc/<pid>/stat` says of a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcStat {
    /// One letter, such as `S` for sleeping and `Z` for a zombie.
    pub state: String,
    pub parent_pid: u32,
    /// Clock ticks between the start of the computer and the start of the process.
    pub start_ticks: String,
}

impl ProcStat {
    /// A zombie, or one that is being removed.
    fn is_over(&self) -> bool {
        matches!(self.state.as_str(), "Z" | "X")
    }
}

/// The tag's value in an environment, which is `NAME=value` entries with a zero after each.
#[must_use]
pub fn find_tag_in_environ(environ: &[u8]) -> Option<String> {
    let value = environ.split(|byte| *byte == 0).find_map(|entry| {
        entry
            .strip_prefix(TASK_PROCESS_TAG_ENV.as_bytes())?
            .strip_prefix(b"=")
    })?;
    Some(String::from_utf8_lossy(value).into_owned())
}

/// Reads a `stat` line. The program's name is in parentheses and can hold any character, so the fields
/// start after the last one.
#[must_use]
pub fn parse_proc_stat(stat: &str) -> Option<ProcStat> {
    let mut after_name = stat.rsplit_once(')')?.1.chars();
    after_name.next();
    let fields = fields_of(after_name.as_str());
    let start_ticks = fields.get(19).filter(|ticks| is_digits(ticks))?;
    Some(ProcStat {
        state: (*fields.first()?).to_owned(),
        parent_pid: fields.get(1)?.parse().ok()?,
        start_ticks: (*start_ticks).to_owned(),
    })
}

fn fields_of(line: &str) -> Vec<&str> {
    trim(line)
        .split(is_space)
        .filter(|field| !field.is_empty())
        .collect()
}

/// An address as `/proc/net/tcp` writes it: 32 bits at a time, each in the computer's own byte order.
#[must_use]
pub fn address_from_proc_hex(hex: &str, little_endian: bool) -> Option<IpAddr> {
    if !matches!(hex.len(), 8 | 32) {
        return None;
    }
    let mut bytes = [0; 16];
    for (word, target) in bytes.chunks_exact_mut(4).take(hex.len() / 8).enumerate() {
        let value = u32::from_str_radix(hex.get(word * 8..word * 8 + 8)?, 16).ok()?;
        target.copy_from_slice(&if little_endian {
            value.to_le_bytes()
        } else {
            value.to_be_bytes()
        });
    }
    let [first, second, third, fourth, ..] = bytes;
    Some(if hex.len() == 8 {
        IpAddr::V4(Ipv4Addr::new(first, second, third, fourth))
    } else {
        address_from_v6(bytes)
    })
}

/// The sockets of `/proc/net/tcp` or `tcp6`, with nobody's pid yet.
#[must_use]
pub fn parse_proc_net_tcp(text: &str, little_endian: bool) -> Vec<SocketRow> {
    let end = |field: &str| {
        let (address, port) = field.split_once(':')?;
        let port = u16::from_str_radix(port, 16).ok()?;
        Some((address_from_proc_hex(address, little_endian)?, port))
    };
    let lines = text.split('\n').skip(1);
    lines
        .filter_map(|line| {
            let fields = fields_of(line);
            let [_, local, remote, state, _, _, _, _, _, inode, ..] = fields[..] else {
                return None;
            };
            let (local_address, local_port) = end(local)?;
            let (remote_address, remote_port) = end(remote)?;
            Some(SocketRow {
                state: match state.to_ascii_uppercase().as_str() {
                    STATE_LISTEN => SocketState::Listen,
                    STATE_ESTABLISHED => SocketState::Established,
                    _ => SocketState::Other,
                },
                local_address,
                local_port,
                remote_address,
                remote_port,
                owner_pids: Vec::new(),
                inode: Some(inode.to_owned()),
            })
        })
        .collect()
}

fn without_deleted_suffix(target: String) -> String {
    match target.strip_suffix(DELETED_SUFFIX) {
        Some(path) => path.to_owned(),
        None => target,
    }
}

/// Who holds which socket, as far as it has been looked up.
#[derive(Default)]
struct SocketOwners {
    by_inode: HashMap<String, IndexSet<u32>>,
    walked: HashSet<u32>,
}

impl SocketOwners {
    fn fill_in(&self, rows: &mut [SocketRow]) {
        for row in rows {
            let owners = row
                .inode
                .as_ref()
                .and_then(|inode| self.by_inode.get(inode));
            row.owner_pids = owners.into_iter().flatten().copied().collect();
        }
    }
}

/// Finds a task's processes on Linux.
#[derive(Debug)]
pub struct LinuxReader<Proc, Signal, Disk> {
    pub proc: Proc,
    pub signals: Signal,
    pub files: Disk,
    /// The user this program runs as.
    pub own_user: u32,
    pub little_endian: bool,
}

impl<Proc: ProcFiles, Signal: Signals, Disk: Files> LinuxReader<Proc, Signal, Disk> {
    fn text(&self, file: &str) -> Result<String, ProcError> {
        let bytes = self.proc.read(file)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn stat(&self, pid: u32) -> Option<ProcStat> {
        parse_proc_stat(&self.text(&format!("{pid}/stat")).ok()?)
    }

    fn is_own_process(&self, pid: u32) -> bool {
        let status = self.text(&format!("{pid}/status")).unwrap_or_default();
        let user = OWN_USER
            .captures(&status)
            .and_then(|found| found[1].parse().ok());
        user == Some(self.own_user)
    }

    /// One process, and whether it is the user's own and hid its environment.
    fn process(&self, pid: u32) -> Option<(ScannedProcess, bool)> {
        let stat = self.stat(pid).filter(|stat| !stat.is_over())?;
        let environ = self.proc.read(&format!("{pid}/environ"));
        let is_hidden = match &environ {
            Ok(_) | Err(ProcError::Missing | ProcError::Ended) => false,
            Err(ProcError::Other(_)) => self.is_own_process(pid),
        };
        let folder = self.proc.link(&format!("{pid}/cwd"));
        let scanned = ScannedProcess {
            pid,
            parent_pid: stat.parent_pid,
            start_key: stat.start_ticks,
            environment_unreadable: environ.is_err(),
            tag: environ
                .ok()
                .and_then(|environ| find_tag_in_environ(&environ)),
            working_directory: folder.ok().map(without_deleted_suffix),
            ..ScannedProcess::default()
        };
        Some((scanned, is_hidden))
    }

    fn role(&self, pid: u32) -> Option<ProcessRole> {
        let program = self
            .proc
            .link(&format!("{pid}/exe"))
            .map(without_deleted_suffix);
        if program.is_ok_and(|path| path.rsplit('/').next() == Some("tmux")) {
            return Some(ProcessRole::Multiplexer);
        }
        let libraries = self.text(&format!("{pid}/maps")).unwrap_or_default();
        GUI_LIBRARY
            .is_match(&libraries)
            .then_some(ProcessRole::VisibleApp)
    }

    fn label(&self, target: &ScannedProcess) -> Option<String> {
        let pid = target.pid;
        self.stat(pid)
            .filter(|stat| stat.start_ticks == target.start_key)?;
        let command_line = self.text(&format!("{pid}/cmdline")).ok()?;
        let whole = command_line.strip_suffix('\0').unwrap_or(&command_line);
        let arguments: Vec<String> = if command_line.is_empty() {
            Vec::new()
        } else {
            whole.split('\0').map(str::to_owned).collect()
        };
        let program = self
            .proc
            .link(&format!("{pid}/exe"))
            .map(without_deleted_suffix);
        let folder = target.working_directory.as_deref();
        Some(label_process(
            program.ok().as_deref(),
            &arguments,
            |candidate| is_file_from(folder, candidate, Platform::Linux, &self.files),
        ))
    }

    fn tcp_table(&self, name: &str) -> Result<Vec<SocketRow>, ProcError> {
        let text = self.text(&format!("net/{name}"))?;
        Ok(parse_proc_net_tcp(&text, self.little_endian))
    }

    fn sockets(&self) -> Result<Vec<SocketRow>, ReaderError> {
        let failed = |name: &str, error: &ProcError| {
            let message = format!("{error}, open '/proc/net/{name}'");
            ReaderError::at(ScanStep::ConnectionList, None, message)
        };
        let mut rows = self
            .tcp_table("tcp")
            .map_err(|error| failed("tcp", &error))?;
        match self.tcp_table("tcp6") {
            // A kernel without IPv6.
            Err(ProcError::Missing) => {}
            table => rows.extend(table.map_err(|error| failed("tcp6", &error))?),
        }
        Ok(rows)
    }

    fn look_up_owners(&self, pids: &[u32], owners: &mut SocketOwners) {
        for &pid in pids {
            if !owners.walked.insert(pid) {
                continue;
            }
            for entry in self.proc.list(&format!("{pid}/fd")).unwrap_or_default() {
                let Ok(target) = self.proc.link(&format!("{pid}/fd/{entry}")) else {
                    continue;
                };
                let socket = target
                    .strip_prefix("socket:[")
                    .and_then(|rest| rest.strip_suffix(']'));
                if let Some(inode) = socket.filter(|inode| is_digits(inode)) {
                    owners
                        .by_inode
                        .entry(inode.to_owned())
                        .or_default()
                        .insert(pid);
                }
            }
        }
    }
}

impl<Proc: ProcFiles, Signal: Signals, Disk: Files> ProcessReader
    for LinuxReader<Proc, Signal, Disk>
{
    /// Kept from the original: a `/proc` that cannot be listed is a computer with no processes. The reap
    /// takes an empty scan for a failed one.
    fn scan(&self, _options: ScanOptions) -> Result<ProcessScan, ReaderError> {
        let mut scan = ProcessScan::default();
        let entries = self.proc.list("").unwrap_or_default();
        let pids = entries
            .iter()
            .filter(|entry| is_digits(entry))
            .filter_map(|entry| entry.parse().ok());
        for (scanned, is_hidden) in pids.filter_map(|pid| self.process(pid)) {
            scan.unreadable_count += u32::from(is_hidden);
            scan.processes.push(scanned);
        }
        for index in seeds_and_descendants(&scan.processes, has_task_tag) {
            let scanned = &mut scan.processes[index];
            scanned.role = self.role(scanned.pid);
        }
        Ok(scan)
    }

    fn kill(&self, target: &ScannedProcess, strength: KillStrength) -> bool {
        let is_same = || {
            self.stat(target.pid)
                .is_some_and(|stat| stat.start_ticks == target.start_key)
        };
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
        match self.text(&format!("{}/stat", target.pid)) {
            Ok(text) => {
                let stat = parse_proc_stat(&text)?;
                Some(stat.start_ticks == target.start_key && !stat.is_over())
            }
            Err(ProcError::Missing | ProcError::Ended) => Some(false),
            Err(ProcError::Other(_)) => None,
        }
    }

    fn connections(
        &self,
        listeners: &[&ScannedProcess],
        clients: &[&ScannedProcess],
    ) -> Result<LocalConnectionRead, ReaderError> {
        let mut rows = self.sockets()?;
        let listener_pids: Vec<u32> = listeners.iter().map(|scanned| scanned.pid).collect();
        let mut owners = SocketOwners::default();
        self.look_up_owners(&listener_pids, &mut owners);
        owners.fill_in(&mut rows);

        let listener_pids: HashSet<u32> = listener_pids.into_iter().collect();
        let listening_pids = listening_pids_of(&rows, &listener_pids);
        let found = connections_to_listeners(&rows, &listener_pids);
        if found.is_empty() {
            return Ok(LocalConnectionRead {
                pairs: Vec::new(),
                listening_pids,
            });
        }
        // Reading every client's open files is slow, so it stops when each connection has its other end.
        let mut unowned: HashSet<String> = found
            .iter()
            .filter_map(|connection| connection.peer)
            .filter(|peer| peer.owner_pids.is_empty())
            .filter_map(|peer| peer.inode.clone())
            .collect();
        let client_pids: IndexSet<u32> = clients.iter().map(|scanned| scanned.pid).collect();
        let remaining: Vec<u32> = client_pids
            .iter()
            .filter(|pid| !owners.walked.contains(pid))
            .copied()
            .collect();
        for batch in remaining.chunks(CLIENT_BATCH) {
            if unowned.is_empty() {
                break;
            }
            self.look_up_owners(batch, &mut owners);
            unowned.retain(|inode| !owners.by_inode.contains_key(inode));
        }
        owners.fill_in(&mut rows);
        Ok(LocalConnectionRead {
            pairs: pair_local_connections(
                &rows,
                &listener_pids,
                &client_pids.into_iter().collect(),
            ),
            listening_pids,
        })
    }
}
