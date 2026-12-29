//! The calls of this Windows computer.

use std::os::windows::io::BorrowedHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use kangentic_run_guard::Fence;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, TCP_TABLE_OWNER_PID_ALL};
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenUser};
use windows::Win32::Storage::FileSystem::GetLongPathNameW;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, IsWow64Process, OpenProcess,
    OpenProcessToken, PROCESS_ACCESS_RIGHTS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::{BOOL, HSTRING};

use crate::process_tag::readers::windows::{
    AddressFamily, Handle, ProcessTimes, Terminator, VisibleWindow, WindowEdges, WindowsApi,
    WindowsProcessRow, window_size,
};

/// `TOKEN_USER` with the longest user id fits.
const TOKEN_USER_BYTES: u32 = 256;
/// The longest path Windows takes, and its closing zero.
const MAX_PATH_UNITS: usize = 32768;

/// Looks at the processes of this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemWindows;

/// Ends processes of this computer that are behind the fence.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemTerminator;

const fn raw(handle: Handle) -> HANDLE {
    HANDLE(std::ptr::with_exposed_provenance_mut(
        handle.0.cast_unsigned(),
    ))
}

fn kept(handle: HANDLE) -> Option<Handle> {
    (!handle.is_invalid()).then(|| Handle(handle.0.expose_provenance().cast_signed()))
}

/// Closes a handle that this module opened for itself.
struct Closing(HANDLE);

impl Drop for Closing {
    fn drop(&mut self) {
        // SAFETY: this module opened the handle, and nothing else has it.
        unsafe { CloseHandle(self.0) }.ok();
    }
}

fn size_of_u32<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

fn length_of(buffer: &[u8]) -> u32 {
    u32::try_from(buffer.len()).unwrap_or(u32::MAX)
}

const fn ticks(time: FILETIME) -> u64 {
    ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64
}

fn row_of(entry: &PROCESSENTRY32W) -> WindowsProcessRow {
    let name = entry.szExeFile.split(|unit| *unit == 0).next();
    WindowsProcessRow {
        pid: entry.th32ProcessID,
        parent_pid: entry.th32ParentProcessID,
        image: String::from_utf16_lossy(name.unwrap_or_default()),
    }
}

/// Called by `EnumWindows` for each window, with the list that `visible_windows` made.
extern "system" fn add_window(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: the calls take a window of this enumeration, and write into values that live here.
    let seen = unsafe {
        let mut pid = 0;
        let mut edges = RECT::default();
        IsWindowVisible(window).as_bool().then(|| {
            GetWindowThreadProcessId(window, Some(&raw mut pid));
            let edges = GetWindowRect(window, &raw mut edges)
                .ok()
                .map(|()| WindowEdges {
                    left: edges.left,
                    top: edges.top,
                    right: edges.right,
                    bottom: edges.bottom,
                });
            let (width, height) = window_size(edges);
            VisibleWindow { pid, width, height }
        })
    };
    let windows =
        std::ptr::with_exposed_provenance_mut::<Vec<VisibleWindow>>(list.0.cast_unsigned());
    // SAFETY: `visible_windows` passed its own list, which outlives the enumeration and is not used
    // elsewhere while it runs.
    unsafe { (*windows).extend(seen.filter(|window| window.pid > 0)) };
    true.into()
}

impl WindowsApi for SystemWindows {
    fn own_pid(&self) -> u32 {
        std::process::id()
    }

    fn now_ms(&self) -> i64 {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    }

    fn list_processes(&self) -> Vec<WindowsProcessRow> {
        // SAFETY: it takes two numbers and gives a handle, which is closed below.
        let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
            return Vec::new();
        };
        let snapshot = Closing(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of_u32::<PROCESSENTRY32W>(),
            ..PROCESSENTRY32W::default()
        };
        let mut rows = Vec::new();
        // SAFETY: `entry` lives through the call, and says its own size.
        let mut is_filled = unsafe { Process32FirstW(snapshot.0, &raw mut entry) }.is_ok();
        while is_filled {
            rows.push(row_of(&entry));
            // SAFETY: as above.
            is_filled = unsafe { Process32NextW(snapshot.0, &raw mut entry) }.is_ok();
        }
        rows
    }

    fn session_of(&self, pid: u32) -> Option<u32> {
        let mut session = 0;
        // SAFETY: it writes one number into `session`.
        unsafe { ProcessIdToSessionId(pid, &raw mut session) }.ok()?;
        Some(session)
    }

    fn open_process(&self, access: u32, pid: u32) -> Option<Handle> {
        // SAFETY: it takes numbers and gives a handle, which the caller closes.
        kept(unsafe { OpenProcess(PROCESS_ACCESS_RIGHTS(access), false, pid) }.ok()?)
    }

    fn close(&self, handle: Handle) {
        // SAFETY: Windows looks the number up, and refuses one that is no open handle.
        unsafe { CloseHandle(raw(handle)) }.ok();
    }

    fn process_times(&self, process: Handle) -> Option<ProcessTimes> {
        let [mut creation, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: it writes one time into each of the four.
        unsafe {
            GetProcessTimes(
                raw(process),
                &raw mut creation,
                &raw mut exit,
                &raw mut kernel,
                &raw mut user,
            )
        }
        .ok()?;
        Some(ProcessTimes {
            creation: ticks(creation),
            exit: ticks(exit),
        })
    }

    fn exit_code(&self, process: Handle) -> Option<u32> {
        let mut code = 0;
        // SAFETY: it writes one number into `code`.
        unsafe { GetExitCodeProcess(raw(process), &raw mut code) }.ok()?;
        Some(code)
    }

    fn token_user(&self, process: Option<Handle>) -> Option<Vec<u8>> {
        // SAFETY: it gives a constant that stands for this program, and needs no closing.
        let process = process.map_or_else(|| unsafe { GetCurrentProcess() }, raw);
        let mut token = HANDLE::default();
        // SAFETY: it writes one handle into `token`, which is closed below.
        unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) }.ok()?;
        let token = Closing(token);
        // Numbers of 8 bytes, because the record starts with a pointer.
        let mut record = vec![0_u64; TOKEN_USER_BYTES as usize / 8];
        let mut written = 0;
        // SAFETY: `record` has the size that is passed, and `written` takes one number.
        unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                Some(record.as_mut_ptr().cast()),
                TOKEN_USER_BYTES,
                &raw mut written,
            )
        }
        .ok()?;
        let mut bytes: Vec<u8> = record.into_iter().flat_map(u64::to_ne_bytes).collect();
        bytes.truncate(written as usize);
        Some(bytes)
    }

    fn is_wow64(&self, process: Handle) -> bool {
        let mut is_wow64 = BOOL::default();
        // SAFETY: it writes one number into `is_wow64`.
        unsafe { IsWow64Process(raw(process), &raw mut is_wow64) }.is_ok() && is_wow64.as_bool()
    }

    fn query_information(&self, process: Handle, class: i32, buffer: &mut [u8]) -> bool {
        // Windows refuses a record that does not start at a multiple of 8.
        let mut record = vec![0_u64; buffer.len().div_ceil(8)];
        let mut written = 0;
        // SAFETY: `record` has at least the size that is passed.
        let status = unsafe {
            NtQueryInformationProcess(
                raw(process),
                PROCESSINFOCLASS(class),
                record.as_mut_ptr().cast(),
                length_of(buffer),
                &raw mut written,
            )
        };
        for (target, byte) in buffer
            .iter_mut()
            .zip(record.into_iter().flat_map(u64::to_ne_bytes))
        {
            *target = byte;
        }
        status.0 == 0
    }

    fn read_memory(&self, process: Handle, address: u64, buffer: &mut [u8]) -> bool {
        let Ok(address) = usize::try_from(address) else {
            return false;
        };
        let address = std::ptr::without_provenance(address);
        // SAFETY: the address is one of the other process, which Windows checks. `buffer` has the size that
        // is passed.
        unsafe {
            ReadProcessMemory(
                raw(process),
                address,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                None,
            )
        }
        .is_ok()
    }

    fn private_usage(&self, process: Handle) -> Option<u64> {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of_u32::<PROCESS_MEMORY_COUNTERS_EX>(),
            ..PROCESS_MEMORY_COUNTERS_EX::default()
        };
        let size = counters.cb;
        // SAFETY: the longer record starts with the shorter one, and the size says which it is.
        let is_read =
            unsafe { K32GetProcessMemoryInfo(raw(process), (&raw mut counters).cast(), size) };
        is_read.as_bool().then_some(counters.PrivateUsage as u64)
    }

    fn long_path(&self, path: &str) -> Option<String> {
        let mut long = vec![0; MAX_PATH_UNITS];
        // SAFETY: the path ends in a zero, and `long` is passed with its size.
        let length = unsafe { GetLongPathNameW(&HSTRING::from(path), Some(&mut long)) };
        let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
        // A longer length is the size it would have needed.
        long.get(..length).map(String::from_utf16_lossy)
    }

    fn visible_windows(&self) -> Vec<VisibleWindow> {
        let mut windows: Vec<VisibleWindow> = Vec::new();
        let list = (&raw mut windows).expose_provenance().cast_signed();
        // Kept from 0.74.0: when the list breaks off, an app whose window is missing in it counts
        // as one with none.
        // SAFETY: `add_window` gets the address of `windows`, which lives until the call is over.
        unsafe { EnumWindows(Some(add_window), LPARAM(list)) }.ok();
        windows
    }

    fn tcp_table(&self, family: AddressFamily, table: &mut [u8], size: &mut u32) -> u32 {
        *size = (*size).min(length_of(table));
        // SAFETY: `size` is at most the size of `table`, and Windows writes no more than that.
        unsafe {
            GetExtendedTcpTable(
                Some(table.as_mut_ptr().cast()),
                size,
                false,
                family as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        }
    }
}

impl Terminator for SystemTerminator {
    fn terminate(&self, pid: u32, process: Handle) -> bool {
        // SAFETY: the caller has the handle open until this comes back.
        let process = unsafe { BorrowedHandle::borrow_raw(raw(process).0) };
        Fence::here().end_held(pid, process).is_ok()
    }
}
