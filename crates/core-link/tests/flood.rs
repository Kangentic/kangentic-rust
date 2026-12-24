//! 100 MB of output does not slow a key press.
//!
//! The bound is loose, because other work shares this computer. `examples/measure.rs` has the numbers.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Core, DataFolder, soon};
use kangentic_core_link::{JoinFrom, OpenTerminal, OutputLimits, Role, Services, TerminalEvent, Window};

const FLOOD: usize = 100 * 1024 * 1024;
const PIECE: usize = 32 * 1024;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flood_does_not_hold_up_a_key() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let core = Core::start(&guard, Role::Terminals, Services::new());
    let window = Window::connect(&guard, Role::Terminals).await.unwrap();

    let OpenTerminal {
        id: flooded,
        output,
        input: mut flooded_keys,
    } = core.terminals.open(OutputLimits::default());
    let (mut view, flooded_input) = window.join_terminal(flooded, JoinFrom::Oldest).await.unwrap();
    let flooding = tokio::spawn(async move {
        for piece in 0..FLOOD / PIECE {
            output.append(&[(piece % 251) as u8; PIECE]);
            output.room().await;
        }
        output.end();
    });
    let reading = tokio::spawn(async move {
        let mut read = 0;
        loop {
            match soon(view.next()).await.unwrap() {
                TerminalEvent::Output { at, bytes } => {
                    assert_eq!(at, read as u64);
                    for (offset, byte) in bytes.iter().enumerate() {
                        assert_eq!(*byte, ((read + offset) / PIECE % 251) as u8);
                    }
                    read += bytes.len();
                }
                TerminalEvent::Ended => return read,
                TerminalEvent::Gap { from, to } => panic!("lost {from} to {to}"),
            }
        }
    });

    // Another terminal, which prints back what is typed into it.
    let mut quiet = core.terminals.open(OutputLimits::default());
    let echo = Arc::clone(&quiet.output);
    tokio::spawn(async move {
        while let Some(keys) = quiet.input.recv().await {
            echo.append(&keys);
        }
    });
    let (mut quiet_view, quiet_input) = window.join_terminal(quiet.id, JoinFrom::Oldest).await.unwrap();

    let mut echoed = Vec::new();
    let mut arrived = Vec::new();
    while !flooding.is_finished() || echoed.len() < 20 {
        let pressed = Instant::now();
        quiet_input.send(b"k").await.unwrap();
        let TerminalEvent::Output { bytes, .. } = soon(quiet_view.next()).await.unwrap() else {
            panic!("the quiet terminal only echoes");
        };
        assert_eq!(bytes, b"k");
        echoed.push(pressed.elapsed());

        // Into the flooded terminal itself, as far as the program behind it.
        let pressed = Instant::now();
        flooded_input.send(b"^C").await.unwrap();
        assert_eq!(soon(flooded_keys.recv()).await.unwrap(), b"^C");
        arrived.push(pressed.elapsed());
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(reading.await.unwrap(), FLOOD);
    for (name, mut times) in [("echo", echoed), ("same terminal", arrived)] {
        times.sort();
        let middle = times[times.len() / 2];
        assert!(
            middle < Duration::from_millis(20),
            "{name}: {middle:?} in the middle of {}",
            times.len()
        );
    }
}

/// A window that stops drawing holds up its own terminal and nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_window_that_reads_nothing_holds_up_only_that_terminal() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let core = Core::start(&guard, Role::Terminals, Services::new());
    let window = Window::connect(&guard, Role::Terminals).await.unwrap();
    let mut stuck = core.terminals.open(OutputLimits::default());
    let (_view, input) = window.join_terminal(stuck.id, JoinFrom::Oldest).await.unwrap();

    let limits = OutputLimits::default();
    let mut written = 0;
    loop {
        stuck.output.append(&[b'x'; PIECE]);
        written += PIECE as u64;
        if tokio::time::timeout(Duration::from_millis(300), stuck.output.room())
            .await
            .is_err()
        {
            break;
        }
        assert!(written < 2 * limits.pause_at, "nothing held the source up");
    }
    input.send(b"^C").await.unwrap();
    assert_eq!(soon(stuck.input.recv()).await.unwrap(), b"^C");

    let other = core.terminals.open(limits);
    let (mut other_view, _input) = window.join_terminal(other.id, JoinFrom::Oldest).await.unwrap();
    other.output.append(b"still here");
    let event = soon(other_view.next()).await.unwrap();
    assert_eq!(
        event,
        TerminalEvent::Output {
            at: 0,
            bytes: b"still here".to_vec()
        }
    );
}

#[tokio::test]
async fn what_is_typed_arrives_whole_and_in_order() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let core = Core::start(&guard, Role::Terminals, Services::new());
    let window = Window::connect(&guard, Role::Terminals).await.unwrap();
    let mut terminal = core.terminals.open(OutputLimits::default());
    let (_view, input) = window.join_terminal(terminal.id, JoinFrom::Oldest).await.unwrap();
    // Raw bytes: a zero, bytes that are no text, and a paste larger than the pipe.
    let typed = [
        b"a".to_vec(),
        vec![0, 0xff, 0x1b],
        vec![b'p'; 1024 * 1024],
        b"\r".to_vec(),
    ];
    for keys in &typed {
        input.send(keys).await.unwrap();
    }
    for keys in &typed {
        assert!(soon(terminal.input.recv()).await.unwrap() == *keys);
    }
}
