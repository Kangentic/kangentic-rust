//! The program that the app puts on a host, run as a program.

use std::process::{Command, Stdio};

fn host_program() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kangentic-host"));
    command.stdin(Stdio::null());
    command
}

/// It starts agents and ends processes, so a computer of a person has to be safe from it.
// runs-here: on Windows and macOS the program refuses before it starts anything or makes a folder.
#[cfg(not(target_os = "linux"))]
#[test]
fn does_nothing_on_a_computer_that_is_not_the_test_container() {
    let folder = tempfile::tempdir().unwrap();
    let ran = host_program()
        .args(["host.js", "daemon", "--dir"])
        .arg(folder.path())
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(1));
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(said.starts_with("kangentic-host: "), "{said}");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[cfg(target_os = "linux")]
mod on_a_host {
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    #[ignore = "needs the VM"]
    fn says_how_it_is_started_when_it_is_told_neither() {
        let ran = host_program().args(["host.js", "serve"]).output().unwrap();
        assert_eq!(ran.status.code(), Some(2));
        assert_eq!(
            String::from_utf8_lossy(&ran.stderr),
            "usage: kangentic-host host.js daemon|relay [--dir <folder>]\n"
        );
    }

    /// The app ends the program on a host with a signal, and reads afterwards why it ended.
    #[test]
    #[ignore = "needs the VM"]
    fn the_daemon_listens_in_its_folder_and_writes_down_the_signal_that_ended_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut daemon = host_program()
            .args(["host.js", "daemon", "--dir"])
            .arg(folder.path())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let socket = folder.path().join("s");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !socket.exists() {
            assert!(Instant::now() < deadline, "the daemon never listened");
            assert!(daemon.try_wait().unwrap().is_none(), "the daemon ended");
            thread::sleep(Duration::from_millis(20));
        }
        // Only the program this test started.
        let asked = Command::new("sh")
            .args(["-c", "kill -TERM \"$1\"", "sh", &daemon.id().to_string()])
            .status()
            .unwrap();
        assert!(asked.success());
        let ended = daemon.wait().unwrap();
        assert_eq!(ended.code(), Some(128 + 15));
        let last = std::fs::read_to_string(folder.path().join("last-exit.json")).unwrap();
        assert!(last.contains("SIGTERM"), "{last}");
    }
}
