//! The real sockets, folders and log of the host program, which only Linux has. It has a program of
//! its own, because it changes the working folder of its process.
#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::os::unix::fs::PermissionsExt;

use bytes::Bytes;
use kangentic_remote_link::connection::StreamEvent;
use kangentic_remote_link::helper::host_program::HostSystem;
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
