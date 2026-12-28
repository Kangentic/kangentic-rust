//! A window leaves a terminal and comes back, and no byte is lost or repeated.
#![expect(clippy::unwrap_used, clippy::panic, reason = "test code")]

mod common;

use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use common::{Core, DataFolder, asked_to, soon, this_program_again};
use kangentic_core_link::{
    JoinFrom, LinkError, OutputLimits, Role, Services, TerminalEvent, TerminalId, TerminalOutput,
    TerminalView, Window,
};

/// Each window but the last reads this much, and up to one piece of output more.
const TURN: usize = 50_000;
/// The window that crashes starts from the first byte and is the third, so this is past the two before.
const CRASH_AFTER: usize = 4 * TURN + 2 * 64 * 1024;

/// Print numbered lines until told to stop, and return every byte printed.
async fn print_lines(output: Arc<TerminalOutput>, stop: Arc<AtomicBool>) -> Vec<u8> {
    let mut printed = Vec::new();
    let mut line = 0_u64;
    while !stop.load(Ordering::Relaxed) {
        let mut piece = Vec::new();
        for _ in 0..400 {
            // Lines of different lengths, so that no piece ends where another did.
            let padding = ".".repeat((line % 61) as usize);
            write!(piece, "line {line} {padding}\r\n").unwrap();
            line += 1;
        }
        output.append(&piece);
        printed.extend(piece);
        output.room().await;
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    output.end();
    printed
}

/// Read into `seen`, whose length is the offset, until it holds `until` bytes or the terminal ends.
async fn read(view: &mut TerminalView, seen: &mut Vec<u8>, until: usize) {
    while seen.len() < until {
        match soon(view.next()).await.unwrap() {
            TerminalEvent::Output { at, bytes } => {
                assert_eq!(at, seen.len() as u64);
                seen.extend(bytes);
            }
            TerminalEvent::Ended => return,
            TerminalEvent::Gap { from, to } => panic!("lost {from} to {to}"),
        }
    }
}

// runs-here: starts only this test program again, which reads a terminal made up here and ends by itself
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn five_leaves_and_rejoins_lose_and_repeat_nothing() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let core = Core::start(&guard, Role::Terminals, Services::new());
    // Enough to hold what is printed while the second process starts.
    let limits = OutputLimits {
        retain: 64 * 1024 * 1024,
        settled: 64 * 1024 * 1024,
        ..OutputLimits::default()
    };
    let terminal = core.terminals.open(limits);
    std::fs::write(
        folder.path().join("terminal"),
        serde_json::to_vec(&terminal.id).unwrap(),
    )
    .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let printing = tokio::spawn(print_lines(Arc::clone(&terminal.output), Arc::clone(&stop)));

    let mut seen = Vec::new();
    for turn in 0..5 {
        let until = seen.len() + TURN;
        if turn == 2 {
            // This window is a process of its own. It writes down what it read, and crashes.
            let mut crashing = this_program_again("read and crash", folder.path())
                .spawn()
                .unwrap();
            let status = soon(tokio::task::spawn_blocking(move || crashing.wait()))
                .await
                .unwrap()
                .unwrap();
            assert!(!status.success());
            let by_the_crashed = std::fs::read(folder.path().join("seen")).unwrap();
            assert!(by_the_crashed.len() >= CRASH_AFTER);
            // It started from the oldest byte, so the window after it goes on where it stopped.
            assert_eq!(by_the_crashed[..seen.len()], seen);
            seen = by_the_crashed;
        } else {
            let window = Window::connect(&guard, Role::Terminals).await.unwrap();
            let from = JoinFrom::Offset(seen.len() as u64);
            let (mut view, _input) = window.join_terminal(terminal.id, from).await.unwrap();
            read(&mut view, &mut seen, until).await;
            assert_eq!(view.position(), seen.len() as u64);
        }
        soon(async {
            while terminal.output.windows() > 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await;
    }

    stop.store(true, Ordering::Relaxed);
    let window = Window::connect(&guard, Role::Terminals).await.unwrap();
    let from = JoinFrom::Offset(seen.len() as u64);
    let (mut view, _input) = window.join_terminal(terminal.id, from).await.unwrap();
    read(&mut view, &mut seen, usize::MAX).await;
    let printed = printing.await.unwrap();
    assert!(
        seen == printed,
        "read {} bytes of {}",
        seen.len(),
        printed.len()
    );
}

/// Not a test of its own: what the second process does.
// runs-here: crashes only itself, and only as the process the test above starts
#[tokio::test]
async fn again() {
    let Some((task, folder)) = asked_to() else {
        return;
    };
    assert_eq!(task, "read and crash");
    let guard = kangentic_run_guard::RunGuard::new(&folder).unwrap();
    let terminal: TerminalId =
        serde_json::from_slice(&std::fs::read(folder.join("terminal")).unwrap()).unwrap();
    let window = Window::connect(&guard, Role::Terminals).await.unwrap();
    let (mut view, _input) = window
        .join_terminal(terminal, JoinFrom::Oldest)
        .await
        .unwrap();
    let mut seen = Vec::new();
    read(&mut view, &mut seen, CRASH_AFTER).await;
    std::fs::write(folder.join("seen"), &seen).unwrap();
    std::process::abort();
}

#[tokio::test]
async fn a_window_away_too_long_is_told_exactly_what_it_missed() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let core = Core::start(&guard, Role::Terminals, Services::new());
    let limits = OutputLimits {
        retain: 1000,
        ..OutputLimits::default()
    };
    let terminal = core.terminals.open(limits);
    let window = Window::connect(&guard, Role::Terminals).await.unwrap();

    terminal.output.append(&[b'a'; 300]);
    let (mut view, _input) = window
        .join_terminal(terminal.id, JoinFrom::Oldest)
        .await
        .unwrap();
    let mut seen = Vec::new();
    read(&mut view, &mut seen, 300).await;
    drop(view);

    terminal.output.append(&[b'b'; 2000]);
    terminal.output.end();
    let (mut view, _input) = window
        .join_terminal(terminal.id, JoinFrom::Offset(300))
        .await
        .unwrap();
    assert_eq!(
        soon(view.next()).await.unwrap(),
        TerminalEvent::Gap {
            from: 300,
            to: 1300
        }
    );
    let mut held = 0;
    while let TerminalEvent::Output { at, bytes } = soon(view.next()).await.unwrap() {
        assert_eq!(at, 1300 + held);
        held += bytes.len() as u64;
    }
    assert_eq!(held, 1000);
    assert_eq!(soon(view.next()).await.unwrap(), TerminalEvent::Ended);
}

#[tokio::test]
async fn refuses_what_it_cannot_continue() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let core = Core::start(&guard, Role::Terminals, Services::new());
    let terminal = core.terminals.open(OutputLimits::default());
    terminal.output.append(b"four");
    let window = Window::connect(&guard, Role::Terminals).await.unwrap();

    let past = window
        .join_terminal(terminal.id, JoinFrom::Offset(5))
        .await
        .err();
    assert!(
        matches!(past, Some(LinkError::PastEnd { asked: 5, end: 4 })),
        "{past:?}"
    );
    // A window that reads it when it is forgotten gets the rest and the end.
    let (mut view, _input) = window
        .join_terminal(terminal.id, JoinFrom::Oldest)
        .await
        .unwrap();
    core.terminals.forget(terminal.id);
    let mut seen = Vec::new();
    read(&mut view, &mut seen, usize::MAX).await;
    assert_eq!(seen, b"four");
    let forgotten = window
        .join_terminal(terminal.id, JoinFrom::Oldest)
        .await
        .err();
    assert!(
        matches!(forgotten, Some(LinkError::UnknownTerminal)),
        "{forgotten:?}"
    );

    // The next run gives out the same terminal ids, for other terminals.
    core.stop().await;
    let core = Core::start(&guard, Role::Terminals, Services::new());
    let other = core.terminals.open(OutputLimits::default());
    assert_eq!(other.id, terminal.id);
    let other_run = window
        .join_terminal(terminal.id, JoinFrom::Oldest)
        .await
        .err();
    assert!(
        matches!(other_run, Some(LinkError::OtherRun)),
        "{other_run:?}"
    );
}
