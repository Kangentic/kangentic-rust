//! Stays in the terminal beside the app that somebody works in: prints what the log gets, and ends the app when the terminal is
//! closed or somebody presses Ctrl+C there.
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

/// How often somebody in this terminal has asked for the end.
pub struct Asked(Arc<AtomicU8>);

impl Asked {
    /// Hears it from now on. Before the supervisor starts, or a Ctrl+C in between would leave the app behind.
    pub fn hear(files: Files) -> Self {
        let asked = Arc::new(AtomicU8::new(0));
        let count = Arc::clone(&asked);
        // Without it Ctrl+C ends this program alone.
        if let Ok(mut terminal) = tauri::async_runtime::block_on(async { Terminal::hear() }) {
            tauri::async_runtime::spawn(async move {
                loop {
                    terminal.says_end().await;
                    if count.fetch_add(1, Ordering::Relaxed) == 0 {
                        // The supervisor asks the app to close, as when somebody clicks there.
                        let _ = fs::write(files.stop(), now_iso());
                    }
                }
            });
        }
        Self(asked)
    }

    /// The second one skips the wait.
    fn is_impatient(&self) -> bool {
        self.0.load(Ordering::Relaxed) > 1
    }
}

/// Until the supervisor with this number has ended, or somebody does not wait for that.
pub fn follow(files: &Files, pid: u32, asked: &Asked) -> ExitCode {
    let mut log = File::open(files.log()).ok();
    loop {
        let runs = files.runs(pid, is_alive);
        // After the question, so its last words are printed too.
        if let Some(log) = &mut log {
            // A terminal that is gone takes no words, and the log file keeps them all.
            let _ = print_what_came(log, &mut io::stdout().lock());
        }
        if !runs || asked.is_impatient() {
            break;
        }
        thread::sleep(LOOK_AGAIN);
    }
    let ended = files.read_record().map(|record| record.exit_code);
    if has_ended_well(ended, asked.is_impatient()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// One that ended without a word has crashed, unless nobody waited for the word.
fn has_ended_well(exit_code: Option<i32>, is_impatient: bool) -> bool {
    exit_code.map_or(is_impatient, |code| code == 0)
}

/// A build prints more than one read takes. A terminal that is gone wants none of it.
fn print_what_came(log: &mut impl Read, terminal: &mut impl Write) -> io::Result<()> {
    let mut words = Vec::new();
    log.read_to_end(&mut words)?;
    terminal.write_all(&words)?;
    terminal.flush()
}

/// What a terminal says when somebody presses Ctrl+C in it or closes it.
#[cfg(windows)]
struct Terminal {
    stops: tokio::signal::windows::CtrlC,
    breaks: tokio::signal::windows::CtrlBreak,
    closes: tokio::signal::windows::CtrlClose,
}

#[cfg(windows)]
impl Terminal {
    fn hear() -> io::Result<Self> {
        use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close};
        Ok(Self {
            stops: ctrl_c()?,
            breaks: ctrl_break()?,
            closes: ctrl_close()?,
        })
    }

    async fn says_end(&mut self) {
        tokio::select! {
            _ = self.stops.recv() => {}
            _ = self.breaks.recv() => {}
            _ = self.closes.recv() => {}
        }
    }
}

#[cfg(unix)]
struct Terminal {
    stops: tokio::signal::unix::Signal,
    ends: tokio::signal::unix::Signal,
    closes: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Terminal {
    /// Inside the runtime, which hears the system for it.
    fn hear() -> io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self {
            stops: signal(SignalKind::interrupt())?,
            ends: signal(SignalKind::terminate())?,
            closes: signal(SignalKind::hangup())?,
        })
    }

    async fn says_end(&mut self) {
        tokio::select! {
            _ = self.stops.recv() => {}
            _ = self.ends.recv() => {}
            _ = self.closes.recv() => {}
        }
    }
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
        let asked = Asked::hear(files.clone());
        // Nothing with this number holds the file, so the app has ended.
        let ended = || format!("{:?}", follow(&files, u32::MAX - 1, &asked));
        for (code, expected) in [(0, ExitCode::SUCCESS), (1, ExitCode::FAILURE)] {
            files.write_record(code).unwrap();
            assert_eq!(ended(), format!("{expected:?}"));
        }
        files.clear_record();
        assert_eq!(
            ended(),
            format!("{:?}", ExitCode::FAILURE),
            "without a word"
        );
    }

    #[test]
    fn only_whoever_does_not_wait_needs_no_word_of_the_end() {
        for (exit_code, is_impatient, ended_well) in [
            (Some(0), false, true),
            (Some(1), true, false),
            (None, false, false),
            (None, true, true),
        ] {
            assert_eq!(has_ended_well(exit_code, is_impatient), ended_well);
        }
        let asked = Asked(Arc::default());
        assert!(!asked.is_impatient());
        asked.0.store(1, Ordering::Relaxed);
        assert!(
            !asked.is_impatient(),
            "the first one waits for the app to close"
        );
        asked.0.store(2, Ordering::Relaxed);
        assert!(asked.is_impatient());
    }
}
