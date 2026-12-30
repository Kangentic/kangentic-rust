//! The real sockets, folders and log of the host program, which only Linux has. It has a program of
//! its own, because it changes the working folder of its process.
#![cfg(target_os = "linux")]

use std::os::unix::fs::{MetadataExt, PermissionsExt};

use bytes::Bytes;
use kangentic_remote_link::connection::StreamEvent;
use kangentic_remote_link::helper::host_program::{EndSignal, HostSystem};
use kangentic_remote_link::helper::system_host::SystemHost;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// runs-here: it opens sockets in a folder of its own, and starts and ends no program.
#[tokio::test]
async fn a_socket_in_its_own_folder_carries_both_ways() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("host/run");
    let folder = folder.to_str().unwrap();
    let system = SystemHost::default();
    system.make_own_folder(folder).unwrap();
    for made in [home.path().join("host"), folder.into()] {
        let mode = std::fs::metadata(made).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    // The socket of each user is named by this number.
    assert_eq!(system.user_id(), std::fs::metadata(folder).unwrap().uid());
    let none = system.start_detached("/no/such/program", &[]).unwrap_err();
    assert_eq!(none.message, "spawn /no/such/program ENOENT");
    let missing = system.enter_folder("/no/such/folder").unwrap_err();
    assert!(
        missing
            .message
            .starts_with("ENOENT: no such file or directory, chdir '")
    );
    assert!(missing.message.ends_with("' -> '/no/such/folder'"));
    system.enter_folder(folder).unwrap();

    let nobody = system.connect("s").await.err().unwrap();
    assert_eq!(nobody.message, "connect ENOENT s");
    let mut connections = system.listen("s").unwrap();
    let taken = system.listen("s").err().unwrap();
    assert_eq!(taken.message, "listen EADDRINUSE: address already in use s");
    let mut socket = system.connect("s").await.unwrap();
    let mut connection = connections.recv().await.unwrap();
    socket.write_all(b"a key").await.unwrap();
    assert_eq!(
        connection.input.recv().await,
        Some(StreamEvent::Data(Bytes::from_static(b"a key")))
    );
    connection.output.write(Bytes::from_static(b"shown"));
    let mut shown = [0; 5];
    socket.read_exact(&mut shown).await.unwrap();
    assert_eq!(&shown, b"shown");

    let name = format!("kangentic-test-lock-{}", std::process::id());
    system.take_lock(&name).unwrap();
    let held = SystemHost::default().take_lock(&name).unwrap_err();
    assert_eq!(held.code.as_deref(), Some("EADDRINUSE"));

    let log = format!("{folder}/daemon.log");
    system.append(&log, "one\n").unwrap();
    system.append(&log, "two\n").unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "one\ntwo\n");
}

/// Set in the program that is to panic, to the file it writes down what happened.
const PANIC_LOG: &str = "KANGENTIC_TEST_PANIC_LOG";

// runs-here: it sends signals to this test program alone, which listens for them, and ends nothing.
#[tokio::test]
async fn each_signal_that_asks_the_daemon_to_end_is_heard() {
    use rustix::process::{Signal, getpid, kill_process};

    let system = SystemHost::default();
    for (sent, heard) in [
        (Signal::HUP, EndSignal::Hangup),
        (Signal::INT, EndSignal::Interrupt),
        (Signal::TERM, EndSignal::Terminate),
    ] {
        let next = system.next_signal().unwrap();
        kill_process(getpid(), sent).unwrap();
        let limit = std::time::Duration::from_secs(30);
        assert_eq!(tokio::time::timeout(limit, next).await, Ok(heard));
    }
}

/// A daemon that stopped taking connections must refuse them, or the app waits for an answer for ever.
// runs-here: it opens a socket in a folder of its own, and starts and ends no program.
#[tokio::test]
async fn a_socket_that_nobody_takes_from_any_more_refuses() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("s");
    let name = path.to_str().unwrap();
    let system = SystemHost::default();
    drop(system.listen(name).unwrap());
    let refused = async {
        loop {
            if let Err(error) = system.connect(name).await {
                return error;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let limit = std::time::Duration::from_secs(30);
    let error = tokio::time::timeout(limit, refused).await.unwrap();
    assert_eq!(error.code.as_deref(), Some("ECONNREFUSED"));
}

/// A panic of the daemon would else be seen by nobody, since nothing reads its output.
// runs-here: it starts only this test program, which panics and ends itself.
#[test]
fn a_panic_is_written_down_and_ends_the_program() {
    if let Ok(log) = std::env::var(PANIC_LOG) {
        SystemHost::default()
            .when_it_panics(Box::new(move |text| std::fs::write(&log, text).unwrap()), 7);
        panic!("the daemon broke");
    }
    let home = tempfile::tempdir().unwrap();
    let log = home.path().join("panic.log");
    let program = std::env::current_exe().unwrap();
    let ended = std::process::Command::new(program)
        .args(["--exact", "a_panic_is_written_down_and_ends_the_program"])
        .env(PANIC_LOG, &log)
        .output()
        .unwrap();
    assert_eq!(ended.status.code(), Some(7));
    let written = std::fs::read_to_string(&log).unwrap();
    assert!(written.contains("the daemon broke"), "{written}");
}
