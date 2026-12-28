//! Reads the processes of a Windows computer.
//!
//! **A process's memory is only read when it is the user's own, in the user's own session.** Reading
//! another program's memory is what a virus scanner looks for, and only these can carry a tag.

mod memory;
mod orphans;
mod tcp;

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

pub use memory::find_tag_in_windows_environment;
pub use orphans::{ProcessStart, RootPin, WindowsOrphans};
pub use tcp::{AddressFamily, parse_tcp_owner_pid_table};

use super::has_task_tag;
use crate::process_tag::connections::{listening_pids_of, pair_local_connections};
use crate::process_tag::label::{is_file_from, label_process, split_windows_command_line};
use crate::process_tag::paths::{Files, Platform};
use crate::process_tag::scan::{
    CommitRead, KillStrength, LocalConnectionRead, ProcessIdentity, ProcessReader, ProcessRole,
    ProcessScan, ReaderError, ScanOptions, ScanStep, ScannedProcess, seeds_and_descendants,
};

/// What a process is opened for. The names are Windows' own.
const PROCESS_TERMINATE: u32 = 0x0001;
const PROCESS_VM_READ: u32 = 0x0010;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

/// The highest pid of the system's own processes, which cannot be opened.
const LAST_SYSTEM_PID: u32 = 4;
/// The exit code of a process that still runs.
const STILL_ACTIVE: u32 = 259;
const CONSOLE_HOSTS: [&str; 2] = ["conhost.exe", "openconsole.exe"];
/// How long one listing answers for processes that cannot be opened.
const LISTING_REUSE_MS: i64 = 1000;
/// 1970, in the 100 nanosecond steps since 1601 that Windows counts.
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICKS_PER_MS: i64 = 10_000;

/// A handle, as a number. One that a call could not give is never made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Handle(pub isize);

/// One process as Windows lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsProcessRow {
    pub pid: u32,
    pub parent_pid: u32,
    /// The program's file name.
    pub image: String,
}

/// When a process started and ended, in 100 nanosecond steps since 1601.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessTimes {
    pub creation: u64,
    /// Zero while it runs.
    pub exit: u64,
}

/// A window at the top level that is not hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleWindow {
    pub pid: u32,
    pub width: i32,
    pub height: i32,
}

/// The edges of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowEdges {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// The calls that look at processes. None of them can end one: see [`Terminator`]. A copy is the same
/// computer, and an open process keeps one to close itself with.
pub trait WindowsApi: Copy {
    fn own_pid(&self) -> u32;

    /// Milliseconds since 1970.
    fn now_ms(&self) -> i64;

    /// `CreateToolhelp32Snapshot` and what is in it. Empty when it failed.
    fn list_processes(&self) -> Vec<WindowsProcessRow>;

    /// `ProcessIdToSessionId`
    fn session_of(&self, pid: u32) -> Option<u32>;

    /// `OpenProcess`
    fn open_process(&self, access: u32, pid: u32) -> Option<Handle>;

    /// `CloseHandle`
    fn close(&self, handle: Handle);

    /// `GetProcessTimes`
    fn process_times(&self, process: Handle) -> Option<ProcessTimes>;

    /// `GetExitCodeProcess`
    fn exit_code(&self, process: Handle) -> Option<u32>;

    /// The `TOKEN_USER` record of the process's token, or of this program's own for `None`.
    fn token_user(&self, process: Option<Handle>) -> Option<Vec<u8>>;

    /// `IsWow64Process`: a 32-bit program.
    fn is_wow64(&self, process: Handle) -> bool;

    /// `NtQueryInformationProcess`. Says whether `buffer` was filled.
    fn query_information(&self, process: Handle, class: i32, buffer: &mut [u8]) -> bool;

    /// `ReadProcessMemory`. Says whether `buffer` was filled.
    fn read_memory(&self, process: Handle, address: u64, buffer: &mut [u8]) -> bool;

    /// `PrivateUsage` of `K32GetProcessMemoryInfo`, in bytes.
    fn private_usage(&self, process: Handle) -> Option<u64>;

    /// `GetLongPathNameW`
    fn long_path(&self, path: &str) -> Option<String>;

    /// `EnumWindows`, for the ones `IsWindowVisible` says yes to.
    fn visible_windows(&self) -> Vec<VisibleWindow>;

    /// `GetExtendedTcpTable` with `TCP_TABLE_OWNER_PID_ALL`. Gives its status, and sets `size` to the
    /// bytes it needs.
    fn tcp_table(&self, family: AddressFamily, table: &mut [u8], size: &mut u32) -> u32;
}

/// The one call that ends a process.
pub trait Terminator {
    /// `TerminateProcess`. Says whether it worked. `pid` is only for the log. The handle says which process it is.
    fn terminate(&self, pid: u32, process: Handle) -> bool;
}

/// The size of a window, which is nothing when its edges could not be read.
#[must_use]
pub fn window_size(edges: Option<WindowEdges>) -> (i32, i32) {
    let edges = edges.unwrap_or_default();
    (
        edges.right.saturating_sub(edges.left),
        edges.bottom.saturating_sub(edges.top),
    )
}

/// Who has a window with an area. A console in a Windows Terminal tab has one without.
#[must_use]
pub fn user_visible_window_pids(windows: &[VisibleWindow]) -> HashSet<u32> {
    let seen = windows.iter();
    seen.filter(|window| window.width > 0 && window.height > 0)
        .map(|window| window.pid)
        .collect()
}

/// An open process, closed when it goes out of use.
#[derive(Debug)]
struct OpenProcess<Api: WindowsApi> {
    api: Api,
    handle: Handle,
}

impl<Api: WindowsApi> OpenProcess<Api> {
    fn open(api: Api, access: u32, pid: u32) -> Option<Self> {
        let handle = api.open_process(access, pid)?;
        Some(Self { api, handle })
    }

    fn creation_time(&self) -> Option<u64> {
        let times = self.api.process_times(self.handle)?;
        (times.creation > 0).then_some(times.creation)
    }

    /// It is the process that was scanned, and not a later one with its pid.
    fn was_created_at(&self, start_key: &str) -> bool {
        self.creation_time()
            .is_some_and(|creation| creation.to_string() == start_key)
    }

    fn exit_time(&self) -> Option<u64> {
        if self.api.exit_code(self.handle)? == STILL_ACTIVE {
            return None;
        }
        let times = self.api.process_times(self.handle)?;
        (times.exit > 0).then_some(times.exit)
    }
}

impl<Api: WindowsApi> Drop for OpenProcess<Api> {
    fn drop(&mut self) {
        self.api.close(self.handle);
    }
}

fn epoch_ms(ticks: u64) -> i64 {
    (ticks.cast_signed() - UNIX_EPOCH_TICKS) / TICKS_PER_MS
}

/// The user in a `TOKEN_USER` record: a pointer and flags, then the id itself.
fn user_id(record: &[u8]) -> Option<&[u8]> {
    const ID_OFFSET: usize = 16;
    const HEADER_BYTES: usize = 8;
    let id = record
        .get(ID_OFFSET..)
        .filter(|id| id.len() >= HEADER_BYTES)?;
    let (revision, part_count) = (id[0], usize::from(id[1]));
    if revision != 1 || part_count > 15 {
        return None;
    }
    id.get(..HEADER_BYTES + 4 * part_count)
}

/// Who this program runs as. Only processes of the same user and session are looked into.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OwnUser {
    session: u32,
    user_id: Vec<u8>,
}

impl OwnUser {
    fn read(api: impl WindowsApi) -> Result<Self, ReaderError> {
        let session = api
            .session_of(api.own_pid())
            .ok_or_else(|| ReaderError::new("the Windows reader could not read its own session"))?;
        let record = api.token_user(None);
        let user_id = record.as_deref().and_then(user_id);
        let user_id = user_id
            .ok_or_else(|| ReaderError::new("the Windows reader could not read its own user"))?
            .to_vec();
        Ok(Self { session, user_id })
    }

    fn owns(&self, process: &OpenProcess<impl WindowsApi>) -> bool {
        let record = process.api.token_user(Some(process.handle));
        record.as_deref().and_then(user_id) == Some(&self.user_id)
    }
}

/// Ends the process that was scanned. The handle is checked and then used, so it cannot become another
/// process in between.
fn terminate<Api: WindowsApi>(
    api: Api,
    terminator: &impl Terminator,
    pid: u32,
    start_key: &str,
) -> bool {
    if start_key.is_empty() {
        return false;
    }
    let access = PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
    OpenProcess::open(api, access, pid).is_some_and(|process| {
        process.was_created_at(start_key) && terminator.terminate(pid, process.handle)
    })
}

/// A listing of the processes, kept for [`LISTING_REUSE_MS`].
#[derive(Debug)]
struct Listing {
    pids: HashSet<u32>,
    taken_at_ms: i64,
}

/// Finds a task's processes on Windows.
#[derive(Debug)]
pub struct WindowsReader<Api, End, Disk> {
    api: Api,
    terminator: End,
    files: Disk,
    listing: Mutex<Option<Listing>>,
}

impl<Api: WindowsApi, End: Terminator, Disk: Files> WindowsReader<Api, End, Disk> {
    pub const fn new(api: Api, terminator: End, files: Disk) -> Self {
        Self {
            api,
            terminator,
            files,
            listing: Mutex::new(None),
        }
    }

    /// Fills in what only the user's own processes tell. Says whether this one hid its environment.
    fn look_into(&self, scanned: &mut ScannedProcess, own: &OwnUser, options: ScanOptions) -> bool {
        let pid = scanned.pid;
        if pid <= LAST_SYSTEM_PID || self.api.session_of(pid) != Some(own.session) {
            return false;
        }
        let limited = OpenProcess::open(self.api, PROCESS_QUERY_LIMITED_INFORMATION, pid);
        let Some(process) = limited else {
            return false;
        };
        if let Some(creation) = process.creation_time() {
            scanned.start_key = creation.to_string();
            scanned.started_at_ms = Some(epoch_ms(creation));
        }
        let exit_code = self.api.exit_code(process.handle);
        scanned.exited = exit_code.is_some_and(|code| code != STILL_ACTIVE);
        let is_own = own.owns(&process);
        drop(process);
        if scanned.exited || !is_own {
            return false;
        }

        if options.read_commit {
            scanned.commit = CommitRead::Unreadable;
        }
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ;
        if let Some(process) = OpenProcess::open(self.api, access, pid) {
            if options.read_commit
                && let Some(bytes) = self.api.private_usage(process.handle)
            {
                scanned.commit = CommitRead::Bytes(bytes);
            }
            let (environment, folder) = memory::read_parameters(&process);
            scanned.working_directory = folder.map(|folder| self.long_path(folder));
            scanned.environment_unreadable = environment.is_none();
            scanned.tag = environment.and_then(|block| find_tag_in_windows_environment(&block));
        } else {
            scanned.environment_unreadable = true;
        }
        scanned.environment_unreadable
    }

    /// A short name such as `RUNNER~1` written out, which is how a task's folder is.
    fn long_path(&self, folder: String) -> String {
        if !folder.contains('~') {
            return folder;
        }
        self.api.long_path(&folder).unwrap_or(folder)
    }

    /// Whether the process is listed. `None` when there is no listing to say so.
    fn is_listed(&self, pid: u32) -> Option<bool> {
        let mut kept = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        let now_ms = self.api.now_ms();
        if let Some(listing) = &*kept
            && now_ms - listing.taken_at_ms < LISTING_REUSE_MS
        {
            return Some(listing.pids.contains(&pid));
        }
        let pids: HashSet<u32> = self
            .api
            .list_processes()
            .iter()
            .map(|row| row.pid)
            .collect();
        let listing = (!pids.is_empty()).then(|| Listing {
            pids,
            taken_at_ms: self.api.now_ms(),
        });
        *kept = listing;
        kept.as_ref().map(|listing| listing.pids.contains(&pid))
    }

    fn label(&self, target: &ScannedProcess) -> Option<String> {
        if target.start_key.is_empty() || target.tag.is_none() {
            return None;
        }
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ;
        let process = OpenProcess::open(self.api, access, target.pid)
            .filter(|process| process.was_created_at(&target.start_key))?;
        let (program, command_line) = memory::read_command(&process);
        let arguments = split_windows_command_line(&command_line.filter(|line| !line.is_empty())?);
        let folder = target.working_directory.as_deref();
        Some(label_process(program.as_deref(), &arguments, |candidate| {
            is_file_from(folder, candidate, Platform::Windows, &self.files)
        }))
    }
}

impl<Api: WindowsApi, End: Terminator, Disk: Files> ProcessReader
    for WindowsReader<Api, End, Disk>
{
    fn scan(&self, options: ScanOptions) -> Result<ProcessScan, ReaderError> {
        let own = OwnUser::read(self.api)?;
        let rows = self.api.list_processes();
        let window_pids = tracing::trace_span!("reap:visible-windows")
            .in_scope(|| user_visible_window_pids(&self.api.visible_windows()));
        let mut scan = ProcessScan::default();
        tracing::trace_span!("reap:read-processes").in_scope(|| {
            for row in rows {
                let is_console_host = CONSOLE_HOSTS.contains(&row.image.to_lowercase().as_str());
                let mut scanned = ScannedProcess {
                    pid: row.pid,
                    parent_pid: row.parent_pid,
                    role: is_console_host.then_some(ProcessRole::ConsoleHost),
                    ..ScannedProcess::default()
                };
                let is_hidden = self.look_into(&mut scanned, &own, options);
                scan.unreadable_count += u32::from(is_hidden);
                scan.processes.push(scanned);
            }
        });
        for index in seeds_and_descendants(&scan.processes, has_task_tag) {
            let scanned = &mut scan.processes[index];
            if window_pids.contains(&scanned.pid) {
                scanned.role = Some(ProcessRole::VisibleApp);
            }
        }
        Ok(scan)
    }

    /// Windows has one way to stop a process, so `strength` changes nothing.
    fn kill(&self, target: &ScannedProcess, _strength: KillStrength) -> bool {
        terminate(self.api, &self.terminator, target.pid, &target.start_key)
    }

    fn describe(&self, targets: &[&ScannedProcess]) -> HashMap<u32, String> {
        let labels = targets.iter();
        labels
            .filter_map(|target| Some((target.pid, self.label(target)?)))
            .collect()
    }

    fn is_running(&self, target: &ProcessIdentity) -> Option<bool> {
        if target.start_key.is_empty() || target.pid <= LAST_SYSTEM_PID {
            return None;
        }
        let own_session = self.api.session_of(self.api.own_pid());
        let session = own_session.and_then(|_| self.api.session_of(target.pid));
        if session.is_some() && session != own_session {
            return Some(false);
        }
        let process = session.and_then(|_| {
            OpenProcess::open(self.api, PROCESS_QUERY_LIMITED_INFORMATION, target.pid)
        });
        let Some(process) = process else {
            // One that is listed and cannot be opened may be the process or not.
            return (!self.is_listed(target.pid)?).then_some(false);
        };
        if process.creation_time()?.to_string() != target.start_key {
            return Some(false);
        }
        Some(self.api.exit_code(process.handle)? == STILL_ACTIVE)
    }

    fn connections(
        &self,
        listeners: &[&ScannedProcess],
        clients: &[&ScannedProcess],
    ) -> Result<LocalConnectionRead, ReaderError> {
        let rows = tracing::trace_span!("reap:tcp-table")
            .in_scope(|| tcp::read_sockets(self.api))
            .map_err(|message| ReaderError::at(ScanStep::ConnectionList, None, message))?;
        let listener_pids = listeners.iter().map(|scanned| scanned.pid).collect();
        let client_pids = clients.iter().map(|scanned| scanned.pid).collect();
        Ok(LocalConnectionRead {
            pairs: pair_local_connections(&rows, &listener_pids, &client_pids),
            listening_pids: listening_pids_of(&rows, &listener_pids),
        })
    }
}
