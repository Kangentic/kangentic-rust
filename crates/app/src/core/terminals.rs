//! A terminal for each task that was opened. It plays a recorded agent session, and then gives back what is
//! typed. No program runs behind it: real ones wait for the virtual machine.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_core_link::{Failure, OpenTerminal, OutputLimits, TerminalOutput, Terminals};
use serde::Deserialize;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::messages::TaskTerminal;

/// 19 seconds of Claude Code, recorded for the original's web demo.
const RECORDING: &str =
    include_str!("../../../../tests/captures/fixtures/demo/contoso-web-claude-terminal.json");

/// The recorded agent never ended, so what it turned on is turned off here: focus reports, bracketed paste,
/// theme reports, the mouse, its key encoding and its scroll region. Then a line of its own below it all.
const AFTER_THE_RECORDING: &str = "\x1b[?1004l\x1b[?2004l\x1b[?2031l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\
     \x1b[<u\x1b[>4;0m\x1b[r\x1b[m\x1b[999;1H\r\n\x1b[?25h";

#[derive(Deserialize)]
struct Recording {
    cols: usize,
    rows: usize,
    stream: Vec<Piece>,
}

#[derive(Deserialize)]
struct Piece {
    /// Milliseconds since the start.
    t: u64,
    data: String,
}

struct Playing {
    about: TaskTerminal,
    output: Arc<TerminalOutput>,
    player: JoinHandle<()>,
}

pub struct TaskTerminals {
    terminals: Arc<Terminals>,
    open: Mutex<HashMap<String, Playing>>,
}

impl TaskTerminals {
    pub fn new(terminals: Arc<Terminals>) -> Self {
        Self {
            terminals,
            open: Mutex::default(),
        }
    }

    /// The task's terminal, which starts now when nobody has asked for it before. It needs a runtime.
    ///
    /// `is_there` says whether there is such a task. It is asked under the lock that [`Self::close`] takes, so
    /// a task that is deleted meanwhile leaves no terminal.
    pub fn open(&self, task_id: &str, is_there: impl FnOnce() -> bool) -> Result<TaskTerminal, Failure> {
        let mut open = self.lock();
        if !is_there() {
            return Err(Failure::new("RefusalError", format!("Task {task_id} not found")));
        }
        if let Some(playing) = open.get(task_id) {
            return Ok(playing.about);
        }
        let recording: Recording =
            serde_json::from_str(RECORDING).map_err(|error| Failure::new("Error", error.to_string()))?;
        let OpenTerminal { id, output, input } = self.terminals.open(OutputLimits::default());
        let about = TaskTerminal {
            terminal: id,
            columns: recording.cols,
            rows: recording.rows,
        };
        let player = tokio::spawn(play(recording, Arc::clone(&output), input));
        let playing = Playing {
            about,
            output,
            player,
        };
        open.insert(task_id.to_owned(), playing);
        Ok(about)
    }

    /// The task is gone, and so is its terminal.
    pub fn close(&self, task_id: &str) {
        let Some(playing) = self.lock().remove(task_id) else {
            return;
        };
        playing.player.abort();
        playing.output.end();
        self.terminals.forget(playing.about.terminal);
    }

    /// Nothing under this lock can leave the map half written, so a poisoned one is still good.
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Playing>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Writes the recording at its own pace. Typing ends the wait: the rest comes at once, and the text after it.
async fn play(recording: Recording, output: Arc<TerminalOutput>, mut input: mpsc::Receiver<Vec<u8>>) {
    let start = Instant::now();
    let mut echo = Echo::new(recording.cols);
    let mut typed = String::new();
    for piece in recording.stream {
        let due = start + Duration::from_millis(piece.t);
        while typed.is_empty() {
            tokio::select! {
                () = sleep_until(due) => break,
                heard = input.recv() => match heard {
                    // A terminal also answers questions and reports its focus this way. That is no typing.
                    Some(bytes) => typed = echo.hear(&bytes),
                    None => return,
                },
            }
        }
        output.append(piece.data.as_bytes());
        output.room().await;
    }
    output.append(AFTER_THE_RECORDING.as_bytes());
    output.append(typed.as_bytes());
    while let Some(bytes) = input.recv().await {
        output.append(echo.hear(&bytes).as_bytes());
        output.room().await;
    }
}

/// Shows typed text the way a simple line editor does: letters, Enter and Backspace.
struct Echo {
    /// What was typed on this row. A row that is full goes on below, and Backspace stays in its row.
    line: String,
    columns: usize,
}

/// The cells a character takes. Two for all but the plain ones, so a row never has more than fit.
fn cells(character: char) -> usize {
    if character.is_ascii() { 1 } else { 2 }
}

impl Echo {
    fn new(columns: usize) -> Self {
        Self {
            line: String::new(),
            columns,
        }
    }

    /// What the terminal has to show for one piece of input. Escape sequences show nothing.
    fn hear(&mut self, bytes: &[u8]) -> String {
        let text = String::from_utf8_lossy(bytes);
        let mut characters = text.chars();
        let mut shown = String::new();
        while let Some(character) = characters.next() {
            match character {
                '\x1b' => skip_sequence(&mut characters),
                '\r' | '\n' => {
                    self.line.clear();
                    shown.push_str("\r\n");
                }
                '\x7f' | '\x08' => {
                    if self.line.pop().is_some() {
                        // The whole line again, because a character can be two cells wide.
                        shown.push_str(&format!("\r{}\x1b[K", self.line));
                    }
                }
                _ if character.is_control() => {}
                _ => {
                    if self.line.chars().map(cells).sum::<usize>() + cells(character) > self.columns {
                        self.line.clear();
                        shown.push_str("\r\n");
                    }
                    self.line.push(character);
                    shown.push(character);
                }
            }
        }
        shown
    }
}

/// Goes past the rest of an escape sequence, whose first character is already read.
fn skip_sequence(characters: &mut std::str::Chars<'_>) {
    match characters.next() {
        // A control sequence ends with a character from `@` to `~`.
        Some('[') => {
            characters.find(|character| ('@'..='~').contains(character));
        }
        // These end with a bell or with `ESC \`.
        Some(']' | 'P' | '_' | '^') => {
            while let Some(character) = characters.next() {
                if character == '\x07' {
                    return;
                }
                if character == '\x1b' {
                    characters.next();
                    return;
                }
            }
        }
        Some('O') => {
            characters.next();
        }
        // The Escape key alone, or a key pressed with Alt.
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(pieces: &[(u64, &str)]) -> Recording {
        let stream = pieces.iter().map(|(t, data)| Piece {
            t: *t,
            data: (*data).to_owned(),
        });
        Recording {
            cols: 80,
            rows: 24,
            stream: stream.collect(),
        }
    }

    #[test]
    fn the_recording_inside_the_program_can_be_read() {
        let recording: Recording = serde_json::from_str(RECORDING).unwrap();
        assert_eq!((recording.cols, recording.rows), (154, 37));
        assert!(recording.stream.is_sorted_by_key(|piece| piece.t));
    }

    #[test]
    fn typed_text_comes_back_and_keys_with_no_text_do_not() {
        let mut echo = Echo::new(80);
        assert_eq!(echo.hear("héllo 🙂".as_bytes()), "héllo 🙂");
        assert_eq!(echo.hear(b"\x7f"), "\rhéllo \x1b[K");
        assert_eq!(echo.hear(b"\r"), "\r\n");
        assert_eq!(echo.hear(b"\x7f"), "", "nothing is left on this line");
        for silent in [
            "\x1b[A",
            "\x1b",
            "\x1b[I",
            "\x1bOP",
            "\x1b[?1;2c",
            "\x1b]10;rgb:ff/ff/ff\x07",
            "\x1bP>|x\x1b\\",
            "\x03",
        ] {
            assert_eq!(echo.hear(silent.as_bytes()), "", "{silent:?}");
        }
        assert_eq!(echo.hear(b"\x1b[200~pasted\x1b[201~"), "pasted");
    }

    #[test]
    fn a_full_row_goes_on_below_and_backspace_stays_in_its_row() {
        let mut echo = Echo::new(4);
        assert_eq!(echo.hear(b"abcd"), "abcd");
        assert_eq!(echo.hear(b"\x7f"), "\rabc\x1b[K");
        assert_eq!(echo.hear("de漢漢".as_bytes()), "d\r\ne漢\r\n漢");
        assert_eq!(echo.hear(b"\x7f\x7f"), "\r\x1b[K", "the row above stays");
    }

    #[tokio::test(start_paused = true)]
    async fn a_recording_keeps_its_pace_until_somebody_types() {
        let limits = OutputLimits::default();
        let folder = tempfile::tempdir().unwrap();
        let guard = kangentic_run_guard::RunGuard::new(folder.path()).unwrap();
        let claim = kangentic_core_link::claim(&guard, kangentic_core_link::Role::Core).unwrap();
        let OpenTerminal { output, .. } = claim.terminals().open(limits);
        let (keys, input) = mpsc::channel(4);
        let pieces = [(0, "a"), (1_000, "b"), (60_000, "c")];
        tokio::spawn(play(recording(&pieces), Arc::clone(&output), input));
        let shown = || String::from_utf8(output.held().1).unwrap();

        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(shown(), "a");
        keys.send(b"\x1b[I".to_vec()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(shown(), "ab", "a focus report does not end the wait");
        keys.send(b"hi".to_vec()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(shown(), format!("abc{AFTER_THE_RECORDING}hi"));
        keys.send(b"!".to_vec()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(shown(), format!("abc{AFTER_THE_RECORDING}hi!"));
    }
}
