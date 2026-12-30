//! The thin layer under the readers: the loops around `libproc`, the runner of small tools, and on Windows
//! the real calls, which only look.

use kangentic_pty_output::process_tag::readers::darwin::DarwinKernel;
use kangentic_pty_output::process_tag::readers::libproc::{LibProc, LibProcKernel};
use kangentic_pty_output::process_tag::readers::tool::SystemTools;
use kangentic_pty_output::process_tag::scan::{ToolFailureCause, ToolRunner};

/// A Mac with this many processes, each with this many open files, of which every 100th is a socket.
struct FakeMac {
    processes: i32,
    files: usize,
}

impl FakeMac {
    fn kernel(processes: i32, files: usize) -> LibProcKernel<Self> {
        LibProcKernel::new(Self { processes, files })
    }
}

fn put(buffer: &mut [u8], offset: usize, value: u32) {
    buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

impl LibProc for FakeMac {
    fn list_all_pids(&self, buffer: &mut [u8]) -> i32 {
        let room = i32::try_from(buffer.len() / 4).unwrap();
        let count = self.processes.min(room);
        for index in 0..count.max(0) {
            put(
                buffer,
                usize::try_from(index).unwrap() * 4,
                index.cast_unsigned() + 1,
            );
        }
        count
    }

    fn pid_info(&self, pid: u32, flavor: i32, buffer: &mut [u8]) -> i32 {
        match (pid, flavor) {
            // The long form is refused for pid 2, and pid 3 is gone.
            (1, 3) | (2, 13) => {
                buffer.fill(1);
                i32::try_from(buffer.len()).unwrap()
            }
            (1, 1) => {
                let count = self.files.min(buffer.len() / 8);
                for index in 0..count {
                    put(buffer, index * 8, u32::try_from(index).unwrap());
                    put(
                        buffer,
                        index * 8 + 4,
                        if index.is_multiple_of(100) { 2 } else { 1 },
                    );
                }
                i32::try_from(count * 8).unwrap()
            }
            _ => -1,
        }
    }

    fn file_info(&self, _: u32, file: i32, flavor: i32, buffer: &mut [u8]) -> i32 {
        assert_eq!(flavor, 3);
        if file == 100 {
            return -1;
        }
        buffer.fill(0);
        put(buffer, 256, 2);
        buffer[268..270].copy_from_slice(&u16::try_from(file).unwrap().to_be_bytes());
        buffer[288] = 1;
        put(buffer, 344, 1);
        792
    }

    fn arguments(&self, pid: u32, buffer: &mut [u8]) -> Option<usize> {
        assert_eq!(buffer.len(), 1024 * 1024);
        buffer[..3].copy_from_slice(b"abc");
        match pid {
            1 => Some(3),
            2 => Some(usize::MAX),
            _ => None,
        }
    }
}

#[test]
fn asks_again_with_more_room_when_a_list_fills_its_buffer() {
    let listed = |processes| FakeMac::kernel(processes, 0).list_pids();
    assert_eq!(listed(3), Ok(vec![1, 2, 3]));
    // A list that just fits may have been cut short too.
    assert_eq!(listed(4096).unwrap().len(), 4096);
    assert_eq!(listed(10_000).unwrap().last(), Some(&10_000));
    assert_eq!(listed(-1), Err("proc_listallpids failed".to_owned()));

    let ports = |files| -> Vec<u16> {
        let sockets = FakeMac::kernel(0, files).tcp_sockets(1).unwrap();
        sockets.iter().map(|socket| socket.local_port).collect()
    };
    // The kernel no longer knew file 100.
    assert_eq!(ports(350), [0, 200, 300]);
    assert_eq!(ports(1024).len(), 10);
    assert_eq!(ports(3000).len(), 29);
    assert_eq!(FakeMac::kernel(0, 0).tcp_sockets(1), None);
    assert_eq!(FakeMac::kernel(0, 5).tcp_sockets(9), None);
}

#[test]
fn falls_back_to_the_short_record_of_another_users_process() {
    let kernel = FakeMac::kernel(0, 0);
    assert!(!kernel.process_row(1).unwrap().start_key.is_empty());
    assert!(kernel.process_row(2).unwrap().start_key.is_empty());
    assert_eq!(kernel.process_row(3), None);
    assert_eq!(kernel.working_directory(1), None);
    assert_eq!(kernel.arguments_record(1), Some(b"abc".to_vec()));
    assert_eq!(kernel.arguments_record(2).unwrap().len(), 1024 * 1024);
    assert_eq!(kernel.arguments_record(3), None);
}

const A_MINUTE: u64 = 60_000;

// runs-here: it starts cargo to print its version, which ends by itself, and one program that does not exist.
#[test]
fn runs_a_tool_and_says_why_one_failed() {
    let tools = SystemTools::new(std::env::vars().collect());
    let version = tools.run(env!("CARGO"), &["--version"], A_MINUTE);
    assert!(version.unwrap().starts_with("cargo "));
    let refused = tools.run(env!("CARGO"), &["--no-such-option"], A_MINUTE);
    assert_eq!(refused, Err(ToolFailureCause::ExitCode));
    let missing = tools.run("kangentic-no-such-program", &[], A_MINUTE);
    assert_eq!(missing, Err(ToolFailureCause::SpawnError));
}

#[test]
#[ignore = "needs the VM"]
fn ends_a_tool_that_takes_too_long() {
    let tools = SystemTools::new(std::env::vars().collect());
    // The test container has no `ping`.
    let (program, arguments): (&str, &[&str]) = if cfg!(windows) {
        ("ping", &["-n", "60", "127.0.0.1"])
    } else {
        ("sleep", &["60"])
    };
    assert_eq!(
        tools.run(program, arguments, 200),
        Err(ToolFailureCause::Timeout)
    );
}

/// A tool that something else ended gave no exit code, and its report says so.
#[cfg(unix)]
#[test]
#[ignore = "needs the VM"]
fn says_that_a_tool_was_ended_by_a_signal() {
    let tools = SystemTools::new(std::env::vars().collect());
    let ended = tools.run("sh", &["-c", "kill -KILL $$"], A_MINUTE);
    assert_eq!(ended, Err(ToolFailureCause::Signal));
}

#[cfg(windows)]
mod windows {
    use std::net::{TcpListener, TcpStream};
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use kangentic_pty_output::process_tag::paths::SystemFiles;
    use kangentic_pty_output::process_tag::readers::system::{SystemWindows, system_reader};
    use kangentic_pty_output::process_tag::readers::tool::SystemTools;
    use kangentic_pty_output::process_tag::readers::windows::{
        AddressFamily, Handle, Terminator, WindowsApi, WindowsReader, parse_tcp_owner_pid_table,
    };
    use kangentic_pty_output::process_tag::scan::{CommitRead, ProcessReader, ScanOptions};
    use kangentic_pty_output::process_tag::tag::TASK_PROCESS_TAG_ENV;

    // runs-here: it only looks at processes.
    #[test]
    fn the_reader_of_this_computer_finds_this_program() {
        let reader = system_reader(SystemTools::new(Vec::new()));
        let scan = reader.scan(ScanOptions { read_commit: false }).unwrap();
        let own_pid = std::process::id();
        assert!(scan.processes.iter().any(|process| process.pid == own_pid));
    }

    /// Ends nothing.
    struct Harmless;

    impl Terminator for Harmless {
        fn terminate(&self, _: u32, _: Handle) -> bool {
            false
        }
    }

    #[test]
    fn tells_the_time_in_milliseconds_since_1970() {
        let since_1970 = || {
            let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            i64::try_from(since.as_millis()).unwrap()
        };
        let before = since_1970();
        let now = SystemWindows.now_ms();
        assert!((before..=since_1970()).contains(&now), "{now}");
    }

    // runs-here: it only looks at processes, and what would end one is a fake. With no tag to find, it starts
    // this test once more with one, and that run ends by itself.
    #[test]
    fn finds_this_program_with_its_tag_and_folder() {
        if std::env::var_os(TASK_PROCESS_TAG_ENV).is_none() {
            let mut tagged = Command::new(std::env::current_exe().unwrap());
            tagged.args([
                "--exact",
                "system_calls::windows::finds_this_program_with_its_tag_and_folder",
            ]);
            tagged.env(TASK_PROCESS_TAG_ENV, "7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7");
            assert!(tagged.output().unwrap().status.success());
            return;
        }
        let reader = WindowsReader::new(SystemWindows, Harmless, SystemFiles);
        let scan = reader.scan(ScanOptions { read_commit: true }).unwrap();
        let own_pid = std::process::id();
        let own = scan
            .processes
            .iter()
            .find(|process| process.pid == own_pid)
            .unwrap();
        // Not with `assert_eq`, which would print what it read.
        assert!(own.tag == std::env::var(TASK_PROCESS_TAG_ENV).ok());
        let folder = own
            .working_directory
            .as_deref()
            .unwrap()
            .trim_end_matches('\\');
        assert!(std::env::current_dir().unwrap().as_os_str() == folder);
        assert!(matches!(own.commit, CommitRead::Bytes(bytes) if bytes > 100_000));
        assert!(!own.exited && !own.environment_unreadable);
        assert_eq!(reader.is_running(&own.identity()), Some(true));
        let labels = reader.describe(&[own]);
        let program = std::env::current_exe().unwrap();
        let name = program.file_stem().unwrap().to_str().unwrap();
        assert!(labels[&own_pid].starts_with(name));
        let mut reused = own.identity();
        reused.start_key.push('0');
        assert_eq!(reader.is_running(&reused), Some(false));
    }

    // runs-here: it opens a port of its own on this computer and reads the list of connections.
    #[test]
    fn finds_both_ends_of_a_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut size = 0;
        SystemWindows.tcp_table(AddressFamily::Ipv4, &mut [], &mut size);
        // Room for connections made meanwhile.
        size += 65_536;
        let mut table = vec![0; usize::try_from(size).unwrap()];
        assert_eq!(
            SystemWindows.tcp_table(AddressFamily::Ipv4, &mut table, &mut size),
            0
        );
        let rows = parse_tcp_owner_pid_table(&table, AddressFamily::Ipv4);
        let [server_port, client_port] =
            [listener.local_addr(), client.local_addr()].map(|end| end.unwrap().port());
        let owners = |local: u16, remote: u16| {
            let mut found = rows.iter();
            found
                .find(|row| row.local_port == local && row.remote_port == remote)
                .map(|row| row.owner_pids.clone())
        };
        let own = Some(vec![std::process::id()]);
        assert_eq!(owners(server_port, client_port), own);
        assert_eq!(owners(client_port, server_port), own);
        assert_eq!(owners(server_port, 0), own);
    }

    // runs-here: it opens a connection of its own and gives Windows less room than it says.
    #[test]
    fn never_lets_a_table_pass_its_buffer() {
        let _listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut table = [7; 8];
        let mut size = 65_536;
        let status = SystemWindows.tcp_table(AddressFamily::Ipv4, &mut table[..4], &mut size);
        assert_ne!(status, 0);
        assert!(size > 4);
        assert_eq!(table[4..], [7; 4]);
    }

    // runs-here: it asks which windows are on the screen.
    #[test]
    fn lists_the_windows_of_a_desktop() {
        let windows = SystemWindows.visible_windows();
        assert!(windows.iter().all(|window| window.pid > 0));
        let own_session = SystemWindows.session_of(SystemWindows.own_pid());
        let has_desktop = SystemWindows.list_processes().iter().any(|process| {
            process.image.eq_ignore_ascii_case("explorer.exe")
                && SystemWindows.session_of(process.pid) == own_session
        });
        assert!(
            !has_desktop
                || windows
                    .iter()
                    .any(|window| window.width > 0 && window.height > 0)
        );
    }

    // runs-here: it asks Windows for the long form of a path.
    #[test]
    fn keeps_a_long_path_and_refuses_a_missing_one() {
        let folder = env!("CARGO_MANIFEST_DIR");
        assert_eq!(SystemWindows.long_path(folder).as_deref(), Some(folder));
        assert_eq!(SystemWindows.long_path("C:\\NOSUCH~9\\x"), None);
        // Not every disk keeps short names.
        let short = "C:\\PROGRA~1";
        if std::path::Path::new(short).exists() {
            let long = SystemWindows.long_path(short).unwrap();
            assert!(!long.contains('~'));
            let real = |path: &str| std::fs::canonicalize(path).unwrap();
            assert_eq!(real(&long), real(short));
        }
    }
}
