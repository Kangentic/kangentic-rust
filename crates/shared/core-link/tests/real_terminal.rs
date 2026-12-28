//! A real terminal through the link, with a program that prints and ends by itself.

use crate::common;

use std::io::{Read, Write};
use std::sync::Arc;

use common::{Core, DataFolder, soon};
use kangentic_core_link::{JoinFrom, OutputLimits, Role, Services, TerminalEvent, Window};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

const LINES: usize = 2000;

fn printing_program() -> CommandBuilder {
    let (shell, arguments) = if cfg!(windows) {
        (
            "cmd.exe",
            ["/d", "/c", "for /L %i in (1,1,2000) do @echo line %i."],
        )
    } else {
        (
            "sh",
            [
                "-u",
                "-c",
                "i=1; while [ $i -le 2000 ]; do echo \"line $i.\"; i=$((i+1)); done",
            ],
        )
    };
    let mut program = CommandBuilder::new(shell);
    program.args(arguments);
    program
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the VM"]
async fn a_window_reads_a_real_terminal_to_its_end_across_a_rejoin() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let core = Core::start(&guard, Role::Terminals, Services::new());
    let mut terminal = core.terminals.open(OutputLimits::default());

    let size = PtySize {
        rows: 50,
        cols: 120,
        pixel_width: 0,
        pixel_height: 0,
    };
    let pair = native_pty_system().openpty(size).unwrap();
    let mut child = pair.slave.spawn_command(printing_program()).unwrap();
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().unwrap();
    let mut writer = pair.master.take_writer().unwrap();

    // Reading a terminal blocks, so it has a thread, which waits while a window is behind.
    let output = Arc::clone(&terminal.output);
    let runtime = tokio::runtime::Handle::current();
    let reading = std::thread::spawn(move || {
        let mut piece = vec![0; 64 * 1024];
        while let Ok(count @ 1..) = reader.read(&mut piece) {
            output.append(&piece[..count]);
            runtime.block_on(output.room());
        }
        output.end();
    });
    std::thread::spawn(move || {
        while let Some(keys) = terminal.input.blocking_recv() {
            if writer.write_all(&keys).is_err() {
                return;
            }
        }
    });
    let ending = tokio::task::spawn_blocking(move || {
        let status = child.wait().unwrap();
        // Windows ends the output only once the terminal itself is closed.
        drop(pair.master);
        status
    });

    let window = Window::connect(&guard, Role::Terminals).await.unwrap();
    let (mut view, input) = window
        .join_terminal(terminal.id, JoinFrom::Oldest)
        .await
        .unwrap();
    // `portable-pty` asks Windows to carry the cursor over, and Windows then prints nothing until it is
    // told where the cursor is.
    input.send(b"\x1b[1;1R").await.unwrap();
    let mut seen = Vec::new();
    loop {
        match soon(view.next()).await.unwrap() {
            TerminalEvent::Output { at, bytes } => {
                assert_eq!(at, seen.len() as u64);
                seen.extend(bytes);
                let from = JoinFrom::Offset(seen.len() as u64);
                (view, _) = window.join_terminal(terminal.id, from).await.unwrap();
            }
            TerminalEvent::Ended => break,
            TerminalEvent::Gap { from, to } => panic!("lost {from} to {to}"),
        }
    }
    assert!(ending.await.unwrap().success());
    reading.join().unwrap();
    let text = String::from_utf8_lossy(&seen);
    assert!(text.contains("line 1."));
    assert!(text.contains(&format!("line {LINES}.")));
}
