//! The browser's processes: the helper and every process under it. Chromium names each one's job on its command
//! line (`--type=renderer`). This only looks.
//!
//! On macOS the helper is the app itself. What an agent starts has a shell between it and the app, and that has no such
//! word, so a browser of the user's own is left out.

use kangentic_browser_pane::{PaneProcess, ProcessKind};

/// One process of this computer.
struct Seen {
    id: u32,
    parent: u32,
}

pub(super) fn of_browser(helper: u32) -> Vec<PaneProcess> {
    tree(helper, &system::processes(), system::command_line)
}

/// Every process under the helper, or none when it has ended.
fn tree(helper: u32, processes: &[Seen], command_line: impl Fn(u32) -> String) -> Vec<PaneProcess> {
    if processes.iter().all(|process| process.id != helper) {
        return Vec::new();
    }
    let mut found = vec![PaneProcess {
        id: helper,
        kind: ProcessKind::Browser,
    }];
    let mut at = 0;
    while let Some(parent) = found.get(at).map(|process| process.id) {
        for child in processes.iter().filter(|process| process.parent == parent) {
            // A number is used again after its process ended. So a list like this can hold a circle, and on Windows
            // a stranger whose parent had the helper's number once. Chromium names the job of each of its own.
            let line = command_line(child.id);
            if line.contains(KIND) && found.iter().all(|known| known.id != child.id) {
                found.push(PaneProcess {
                    id: child.id,
                    kind: kind_of(&line),
                });
            }
        }
        at += 1;
    }
    found
}

const KIND: &str = "--type=";

/// A command line whose arguments are known one by one, without the ones that only hold the word, such as a shell's
/// `rg --type=js`.
#[cfg(any(target_os = "macos", test))]
fn line_of(mut arguments: Vec<String>) -> String {
    arguments.retain(|argument| argument.starts_with(KIND) || !argument.contains(KIND));
    arguments.join("\0")
}

fn kind_of(command_line: &str) -> ProcessKind {
    let kind = command_line
        .split(KIND)
        .nth(1)
        .and_then(|rest| rest.split([' ', '"', '\0']).next());
    match kind {
        Some("renderer") => ProcessKind::Page,
        Some("gpu-process") => ProcessKind::Gpu,
        Some("utility") => ProcessKind::Utility,
        _ => ProcessKind::Other,
    }
}

#[cfg(windows)]
mod system {
    use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
    use windows::Win32::Foundation::{CloseHandle, UNICODE_STRING};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    use super::Seen;

    /// `ProcessCommandLineInformation`, which the headers leave out. Since Windows 8.1 it needs no right to read
    /// the process's memory.
    const COMMAND_LINE: PROCESSINFOCLASS = PROCESSINFOCLASS(60);

    pub(super) fn processes() -> Vec<Seen> {
        let mut seen = Vec::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: the list is made and closed here, and `entry` says its own size.
        unsafe {
            let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return seen;
            };
            let mut next = Process32FirstW(list, &mut entry);
            while next.is_ok() {
                seen.push(Seen {
                    id: entry.th32ProcessID,
                    parent: entry.th32ParentProcessID,
                });
                next = Process32NextW(list, &mut entry);
            }
            let _ = CloseHandle(list);
        }
        seen
    }

    pub(super) fn command_line(process: u32) -> String {
        // A command line has at most 32,767 characters. As `u64` the buffer is aligned for the structure in it.
        let mut buffer = vec![0u64; 8200];
        let size = u32::try_from(size_of_val(buffer.as_slice())).unwrap_or_default();
        // SAFETY: the handle can only read, and is closed here. The buffer has the size given, and Windows puts a
        // `UNICODE_STRING` at its start whose text lies behind it in the same buffer.
        unsafe {
            let Ok(opened) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
                return String::new();
            };
            let start = buffer.as_mut_ptr().cast();
            let read = NtQueryInformationProcess(opened, COMMAND_LINE, start, size, &mut 0);
            let _ = CloseHandle(opened);
            if read.is_err() {
                return String::new();
            }
            let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
            if text.Buffer.is_null() {
                return String::new();
            }
            let units = std::slice::from_raw_parts(text.Buffer.0, usize::from(text.Length) / 2);
            String::from_utf16_lossy(units)
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::Seen;

    pub(super) fn processes() -> Vec<Seen> {
        let folders = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        folders
            .filter_map(|folder| folder.file_name().to_str()?.parse().ok())
            .filter_map(|id: u32| {
                let status = std::fs::read_to_string(format!("/proc/{id}/stat")).ok()?;
                // `42 (a name) S 7 ...`, and the name may hold anything.
                let parent = status.rsplit_once(')')?.1.split_whitespace().nth(1)?;
                Some(Seen {
                    id,
                    parent: parent.parse().ok()?,
                })
            })
            .collect()
    }

    pub(super) fn command_line(process: u32) -> String {
        let line = std::fs::read(format!("/proc/{process}/cmdline")).unwrap_or_default();
        String::from_utf8_lossy(&line).into_owned()
    }
}

#[cfg(target_os = "macos")]
mod system {
    use kangentic_pty_output::process_tag::readers::darwin::{DarwinKernel, arguments_of};
    use kangentic_pty_output::process_tag::readers::libproc::LibProcKernel;
    use kangentic_pty_output::process_tag::readers::system::SystemLibProc;

    use super::Seen;

    pub(super) fn processes() -> Vec<Seen> {
        let kernel = LibProcKernel::new(SystemLibProc);
        let every = kernel.list_pids().unwrap_or_default();
        let rows = every.into_iter().filter_map(|id| kernel.process_row(id));
        rows.map(|row| Seen {
            id: row.pid,
            parent: row.parent_pid,
        })
        .collect()
    }

    pub(super) fn command_line(process: u32) -> String {
        let record = LibProcKernel::new(SystemLibProc).arguments_record(process);
        let arguments = record.and_then(|record| arguments_of(&record));
        arguments.map_or_else(String::new, |(_, arguments)| super::line_of(arguments))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_known_by_its_command_line() {
        for (line, kind) in [
            (
                r#""C:\app\helper.exe" --type=renderer --lang=en"#,
                ProcessKind::Page,
            ),
            ("/app/helper\0--type=gpu-process\0--x\0", ProcessKind::Gpu),
            ("helper --type=utility", ProcessKind::Utility),
            ("helper --type=zygote", ProcessKind::Other),
            ("helper", ProcessKind::Other),
        ] {
            assert_eq!(kind_of(line), kind, "{line}");
        }
    }

    #[test]
    fn the_browsers_processes_are_the_helper_and_chromiums_under_it() {
        let seen = [(5, 1), (6, 5), (7, 6), (8, 5), (9, 4), (5, 7), (10, 8)]
            .map(|(id, parent)| Seen { id, parent });
        let line = |id| match id {
            6 => "helper --type=zygote".to_owned(),
            7 => "helper --type=renderer".to_owned(),
            // Its parent had the number 5 before the helper.
            8 => "notepad".to_owned(),
            // Also the one under it, 10.
            _ => "helper --type=utility".to_owned(),
        };
        let found: Vec<_> = tree(5, &seen, line)
            .iter()
            .map(|one| (one.id, one.kind))
            .collect();
        let expected = [
            (5, ProcessKind::Browser),
            (6, ProcessKind::Other),
            (7, ProcessKind::Page),
        ];
        assert_eq!(found, expected);
        assert!(tree(3, &seen, line).is_empty());
    }

    #[test]
    fn a_word_inside_another_argument_makes_no_process_of_chromium() {
        let line = |arguments: &[&str]| {
            line_of(
                arguments
                    .iter()
                    .map(|&argument| argument.to_owned())
                    .collect(),
            )
        };
        assert!(!line(&["/bin/sh", "-c", "rg --type=js x"]).contains(KIND));
        assert_eq!(
            kind_of(&line(&["app Helper", "--type=utility"])),
            ProcessKind::Utility
        );
    }

    #[test]
    fn this_process_and_its_command_line_can_be_read() {
        let me = std::process::id();
        assert!(system::processes().iter().any(|process| process.id == me));
        assert!(system::command_line(me).contains("chromium_pane"));
    }

    /// Only reads the list of processes.
    #[test]
    fn the_helper_that_runs_comes_first_and_a_process_that_does_not_has_no_line() {
        let me = std::process::id();
        let first = of_browser(me).first().map(|one| (one.id, one.kind));
        assert_eq!(first, Some((me, ProcessKind::Browser)));
        assert_eq!(system::command_line(0), "");
    }
}
