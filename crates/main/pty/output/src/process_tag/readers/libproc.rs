//! Asks the kernel of a Mac through `libproc`, and grows a buffer that turns out too small.

use std::sync::{Mutex, PoisonError};

use super::darwin::{
    BSD_INFO_BYTES, DarwinKernel, DarwinProcessRow, SHORT_BSD_INFO_BYTES, parse_bsd_info,
    parse_current_directory, parse_short_bsd_info, parse_socket_info,
};
use super::u32_at;
use crate::process_tag::connections::SocketRow;

const PROC_PIDLISTFDS: i32 = 1;
const PROC_PIDTBSDINFO: i32 = 3;
const PROC_PIDVNODEPATHINFO: i32 = 9;
const PROC_PIDT_SHORTBSDINFO: i32 = 13;
const PROC_PIDFDSOCKETINFO: i32 = 3;

const PID_BYTES: usize = 4;
const INITIAL_PIDS: usize = 4096;
const VNODE_PATH_INFO_BYTES: usize = 2352;
const ARGUMENTS_BYTES: usize = 1024 * 1024;
const FILE_BYTES: usize = 8;
const INITIAL_FILES: usize = 1024;
const MAX_FILES: usize = 1024 * 1024;
const SOCKET_FILE: u32 = 2;
const SOCKET_INFO_BYTES: usize = 1024;

/// The calls of `libproc`, and the one `sysctl` this needs. Each fills a buffer and says how many bytes
/// it wrote, or 0 or less when it failed.
pub trait LibProc {
    /// `proc_listallpids`, which counts pids and not bytes.
    fn list_all_pids(&self, buffer: &mut [u8]) -> i32;

    /// `proc_pidinfo`
    fn pid_info(&self, pid: u32, flavor: i32, buffer: &mut [u8]) -> i32;

    /// `proc_pidfdinfo`
    fn file_info(&self, pid: u32, file: i32, flavor: i32, buffer: &mut [u8]) -> i32;

    /// `sysctl` with `KERN_PROCARGS2`. `None` when it failed.
    fn arguments(&self, pid: u32, buffer: &mut [u8]) -> Option<usize>;
}

/// The kernel of this Mac.
#[derive(Debug)]
pub struct LibProcKernel<Calls> {
    calls: Calls,
    /// A megabyte, so it is kept between processes.
    arguments: Mutex<Vec<u8>>,
}

impl<Calls: LibProc> LibProcKernel<Calls> {
    pub const fn new(calls: Calls) -> Self {
        Self {
            calls,
            arguments: Mutex::new(Vec::new()),
        }
    }

    /// A record of a fixed size, or `None` when the kernel wrote another number of bytes.
    fn record(&self, pid: u32, flavor: i32, bytes: usize) -> Option<Vec<u8>> {
        let mut record = vec![0; bytes];
        let written = self.calls.pid_info(pid, flavor, &mut record);
        (usize::try_from(written) == Ok(bytes)).then_some(record)
    }
}

impl<Calls: LibProc> DarwinKernel for LibProcKernel<Calls> {
    fn list_pids(&self) -> Result<Vec<u32>, String> {
        let mut buffer = vec![0; INITIAL_PIDS * PID_BYTES];
        loop {
            let count = usize::try_from(self.calls.list_all_pids(&mut buffer))
                .map_err(|_| "proc_listallpids failed".to_owned())?;
            // A full buffer may have cut the list short.
            if count * PID_BYTES < buffer.len() {
                return Ok((0..count)
                    .filter_map(|index| u32_at(&buffer, index * PID_BYTES))
                    .collect());
            }
            buffer = vec![0; buffer.len() * 2];
        }
    }

    fn process_row(&self, pid: u32) -> Option<DarwinProcessRow> {
        // The long form is refused for another user's process.
        match self.record(pid, PROC_PIDTBSDINFO, BSD_INFO_BYTES) {
            Some(record) => parse_bsd_info(&record),
            None => parse_short_bsd_info(&self.record(
                pid,
                PROC_PIDT_SHORTBSDINFO,
                SHORT_BSD_INFO_BYTES,
            )?),
        }
    }

    fn working_directory(&self, pid: u32) -> Option<String> {
        parse_current_directory(&self.record(pid, PROC_PIDVNODEPATHINFO, VNODE_PATH_INFO_BYTES)?)
    }

    fn arguments_record(&self, pid: u32) -> Option<Vec<u8>> {
        let mut buffer = self
            .arguments
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        buffer.resize(ARGUMENTS_BYTES, 0);
        let length = self.calls.arguments(pid, &mut buffer)?;
        Some(buffer[..length.min(ARGUMENTS_BYTES)].to_vec())
    }

    fn tcp_sockets(&self, pid: u32) -> Option<Vec<SocketRow>> {
        let mut files = vec![0; INITIAL_FILES * FILE_BYTES];
        let filled = loop {
            let filled = self.calls.pid_info(pid, PROC_PIDLISTFDS, &mut files);
            let filled = usize::try_from(filled).ok().filter(|filled| *filled > 0)?;
            if filled < files.len() || files.len() >= MAX_FILES * FILE_BYTES {
                break filled;
            }
            files = vec![0; files.len() * 2];
        };
        files.truncate(filled);
        let mut info = vec![0; SOCKET_INFO_BYTES];
        let sockets = files.chunks_exact(FILE_BYTES).filter_map(|file| {
            if u32_at(file, 4)? != SOCKET_FILE {
                return None;
            }
            let number = u32_at(file, 0)?.cast_signed();
            let size = self
                .calls
                .file_info(pid, number, PROC_PIDFDSOCKETINFO, &mut info);
            parse_socket_info(info.get(..usize::try_from(size).ok()?)?, pid)
        });
        Some(sockets.collect())
    }
}
