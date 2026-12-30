//! Hears how the browser's process for the graphics ended. Chromium knows it, starts the next one and tells nobody. The browser
//! says when it starts one, and the app looks for that process and waits for its end.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kangentic_browser_pane::{ProcessFailure, ProcessFailureReason, ProcessKind};

use super::desk::lock;
use super::processes;

/// How long a process may take to be there once the browser has said that it starts one. One that never comes is not told.
const COMES_WITHIN: Duration = Duration::from_secs(5);
const LOOKS_AGAIN: Duration = Duration::from_millis(10);

/// A process by its number and the time it started, because Windows gives a number to another one later.
type Known = (u32, u64);

/// The processes that somebody watches or has watched.
#[derive(Default)]
pub(super) struct Graphics(Arc<Mutex<HashSet<Known>>>);

impl Graphics {
    /// Watches the next one that `browser` has and nobody knows. `tells` hears of it unless it ended as it should.
    pub(super) fn watch(&self, browser: u32, tells: impl FnOnce(ProcessFailure) + Send + 'static) {
        let known = Arc::clone(&self.0);
        thread::spawn(move || {
            let end = Instant::now() + COMES_WITHIN;
            let process = loop {
                if let Some(process) = next(browser, &known) {
                    break process;
                }
                if Instant::now() >= end {
                    return;
                }
                thread::sleep(LOOKS_AGAIN);
            };
            if let Some(failure) = process.wait().and_then(failure) {
                tells(failure);
            }
        });
    }
}

fn next(browser: u32, known: &Mutex<HashSet<Known>>) -> Option<system::Process> {
    let all = processes::of_browser(browser);
    let graphics = all.iter().filter(|one| one.kind == ProcessKind::Gpu);
    graphics
        .filter_map(|one| system::Process::open(one.id))
        .find(|process| lock(known).insert(process.is))
}

/// What Chromium makes of the code that a process ended with. None for one that was done, such as the one that only looks what
/// the graphics card can do.
fn failure(code: u32) -> Option<ProcessFailure> {
    let reason = match code {
        0 => return None,
        // Ended by somebody, by a debugger, or with the session of the user.
        1 | 0xC000_0354 | 0xC000_013A | 0x4001_0004 => ProcessFailureReason::Terminated,
        // The limit of the sandbox, and Chromium's own word.
        7012 | 0xE000_0008 => ProcessFailureReason::OutOfMemory,
        _ => ProcessFailureReason::Crashed,
    };
    Some(ProcessFailure {
        kind: ProcessKind::Gpu,
        reason,
        exit_code: Some(code.cast_signed()),
    })
}

mod system {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows::Win32::Foundation::{FILETIME, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, INFINITE, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    use super::Known;

    /// A process that can be waited for.
    pub(super) struct Process {
        handle: OwnedHandle,
        pub(super) is: Known,
    }

    impl Process {
        /// None for one that is gone.
        pub(super) fn open(id: u32) -> Option<Self> {
            let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
            // SAFETY: the handle is new, and nobody else owns it.
            let handle = unsafe {
                let opened = OpenProcess(rights, false, id).ok()?;
                OwnedHandle::from_raw_handle(opened.0)
            };
            let [mut started, mut rest @ ..] = [FILETIME::default(); 4];
            let [ended, kernel, user] = &mut rest;
            // SAFETY: the handle is open, and the four times outlive the call.
            unsafe {
                GetProcessTimes(raw(&handle), &mut started, ended, kernel, user).ok()?;
            }
            let high = u64::from(started.dwHighDateTime) << 32;
            let is = (id, high | u64::from(started.dwLowDateTime));
            Some(Self { handle, is })
        }

        /// Its exit code, once it has ended.
        pub(super) fn wait(self) -> Option<u32> {
            let mut code = 0;
            // SAFETY: the handle is open until this returns, and `code` outlives the call.
            unsafe {
                if WaitForSingleObject(raw(&self.handle), INFINITE) != WAIT_OBJECT_0 {
                    return None;
                }
                GetExitCodeProcess(raw(&self.handle), &mut code).ok()?;
            }
            Some(code)
        }
    }

    fn raw(handle: &OwnedHandle) -> HANDLE {
        HANDLE(handle.as_raw_handle())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::windows::process::CommandExt as _;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn the_code_of_a_process_says_why_it_ended() {
        use ProcessFailureReason::{Crashed, OutOfMemory, Terminated};
        for (code, reason) in [
            (1, Terminated),
            (0x4001_0004, Terminated),
            (0xC000_013A, Terminated),
            (7012, OutOfMemory),
            (0xE000_0008, OutOfMemory),
            (0xC000_0005, Crashed),
            (0xC000_026B, Crashed),
        ] {
            let failure = failure(code).unwrap();
            assert_eq!((failure.kind, failure.reason), (ProcessKind::Gpu, reason));
            assert_eq!(failure.exit_code, Some(code.cast_signed()));
        }
        assert_eq!(failure(0), None);
    }

    /// A program of Windows that has the word for a process of the graphics in its command line. It ends with `code` once
    /// somebody writes a line.
    fn stand_in(code: u32) -> Child {
        let mut command = Command::new("cmd.exe");
        command.raw_arg(format!(
            "/d /c set /p x=& exit {code} & rem --type=gpu-process"
        ));
        command.stdin(Stdio::piped()).stdout(Stdio::null());
        command.spawn().unwrap()
    }

    // runs-here: its only processes are two of `cmd.exe` that it starts itself and that end by themselves
    #[test]
    fn each_process_is_told_once_with_its_own_code() {
        let me = std::process::id();
        let graphics = Graphics::default();
        let (told, hears) = channel();
        let watch = || {
            let told = told.clone();
            graphics.watch(me, move |failure| {
                let _ = told.send(failure.exit_code);
            });
        };
        let ends = |mut child: Child| {
            child.stdin.take().unwrap().write_all(b"\r\n").unwrap();
            child.wait().unwrap();
        };
        let waits = Duration::from_secs(20);
        // The first is still there when the second starts, and the browser says that of each.
        watch();
        // The browser says it before the process is there.
        thread::sleep(LOOKS_AGAIN * 20);
        let first = stand_in(77);
        while lock(&graphics.0).is_empty() {
            thread::sleep(LOOKS_AGAIN);
        }
        watch();
        let second = stand_in(78);
        while lock(&graphics.0).len() < 2 {
            thread::sleep(LOOKS_AGAIN);
        }
        ends(second);
        assert_eq!(hears.recv_timeout(waits), Ok(Some(78)));
        ends(first);
        assert_eq!(hears.recv_timeout(waits), Ok(Some(77)));
        assert!(hears.try_recv().is_err());
    }
}
