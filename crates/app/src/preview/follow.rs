//! Stays in the terminal beside the app that somebody works in, as `scripts/dev.js` does: prints what the log gets, and ends the app
//! when the terminal is closed or somebody presses Ctrl+C there.
//!
//! The app itself runs without this program. Whoever ends this one by force leaves the app as it is.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::Duration;

use super::files::{Files, is_alive, now_iso};

const LOOK_AGAIN: Duration = Duration::from_millis(250);

/// Until the supervisor with this number has ended, or somebody asked twice for the end. The second one skips the wait.
pub fn follow(files: &Files, pid: u32) -> ExitCode {
    let asked = Arc::new(AtomicU8::new(0));
    hear_the_terminal(files.clone(), &asked);
    let mut log = File::open(files.log()).ok();
    loop {
        let runs = files.runs(pid, is_alive);
        // After the question, so its last words are printed too.
        if let Some(log) = &mut log {
            let _ = print_what_came(log, &mut io::stdout().lock());
        }
        if !runs || asked.load(Ordering::Relaxed) > 1 {
            break;
        }
        thread::sleep(LOOK_AGAIN);
    }
    let ended = files.read_record().map(|record| record.exit_code);
    match ended {
        None | Some(0) => ExitCode::SUCCESS,
        Some(_) => ExitCode::FAILURE,
    }
}

/// A build prints more than one read takes. A terminal that is gone wants none of it.
fn print_what_came(log: &mut impl Read, terminal: &mut impl Write) -> io::Result<()> {
    let mut words = Vec::new();
    log.read_to_end(&mut words)?;
    terminal.write_all(&words)?;
    terminal.flush()
}

fn hear_the_terminal(files: Files, asked: &Arc<AtomicU8>) {
    let asked = Arc::clone(asked);
    tauri::async_runtime::spawn(async move {
        while terminal_says_end().await.is_ok() {
            if asked.fetch_add(1, Ordering::Relaxed) == 0 {
                // The supervisor asks the app to close, as when somebody clicks there.
                let _ = fs::write(files.stop(), now_iso());
            }
        }
    });
}

#[cfg(windows)]
async fn terminal_says_end() -> io::Result<()> {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close};
    let (mut stops, mut breaks, mut closes) = (ctrl_c()?, ctrl_break()?, ctrl_close()?);
    tokio::select! {
        _ = stops.recv() => {}
        _ = breaks.recv() => {}
        _ = closes.recv() => {}
    }
    Ok(())
}

#[cfg(unix)]
async fn terminal_says_end() -> io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut stops = signal(SignalKind::interrupt())?;
    let mut ends = signal(SignalKind::terminate())?;
    let mut closes = signal(SignalKind::hangup())?;
    tokio::select! {
        _ = stops.recv() => {}
        _ = ends.recv() => {}
        _ = closes.recv() => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // runs-here: it reads files, and the program it asks for is one that is not there.
    #[test]
    fn prints_what_is_new_and_ends_as_the_app_did() {
        let checkout = tempfile::tempdir().unwrap();
        let log = checkout.path().join("log");
        fs::write(&log, "one\n").unwrap();
        let mut reader = File::open(&log).unwrap();
        let mut terminal = Vec::new();
        print_what_came(&mut reader, &mut terminal).unwrap();
        fs::write(&log, "one\ntwo\n").unwrap();
        print_what_came(&mut reader, &mut terminal).unwrap();
        assert_eq!(String::from_utf8(terminal).unwrap(), "one\ntwo\n");

        let files = Files::new(checkout.path(), 5174);
        files.make_folders().unwrap();
        for (code, expected) in [(0, ExitCode::SUCCESS), (1, ExitCode::FAILURE)] {
            files.write_record(code).unwrap();
            // Nothing with this number holds the file, so the app has ended.
            let ended = follow(&files, u32::MAX - 1);
            assert_eq!(format!("{ended:?}"), format!("{expected:?}"));
        }
        files.clear_record();
    }
}
