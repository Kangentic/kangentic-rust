//! A terminal as the core uses it, and the task that brings its output to the core.
//!
//! What reads a terminal hands the bytes over through a channel with little room, so a program that
//! prints faster than the core reads is held up by the system, as node-pty's `pause` does it.

use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::text_decoder::Utf8Decoder;
use kangentic_core_link::TerminalOutput;
use kangentic_remote_link::error::RemoteError;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::yield_now;
use tokio::time::{Instant, sleep_until};

use crate::protocol::RawArguments;

/// What to start, and how large its screen is.
#[derive(Debug, Clone, Copy)]
pub struct TerminalStart<'a> {
    pub file: &'a str,
    pub args: &'a RawArguments,
    pub cwd: &'a str,
    pub env: &'a Environment,
    pub columns: u32,
    pub rows: u32,
    /// `TERM`
    pub name: &'a str,
}

/// Why a terminal did not start.
#[derive(Debug, Clone, PartialEq)]
pub enum StartFailure {
    /// It was refused before anything ran. node-pty throws this.
    Refused(RemoteError),
    /// Windows made the console and could not start the program in it. node-pty tells this as an exit.
    NotStarted {
        /// What Windows calls the error.
        code: u32,
    },
}

/// How a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalExit {
    pub code: i64,
    pub signal: Option<i64>,
}

/// A terminal that runs. No call waits for the program in it.
pub trait Terminal {
    fn pid(&self) -> u32;

    /// Hands text to the thread that writes.
    ///
    /// # Errors
    /// When the terminal takes no more input.
    fn write(&self, data: &str) -> io::Result<()>;

    /// Whether it still takes input.
    fn is_open(&self) -> bool;

    /// # Errors
    /// When the program has ended, or the system refuses the size.
    fn resize(&self, columns: u32, rows: u32) -> io::Result<()>;

    /// # Errors
    /// When the system could not end the program.
    fn kill(&self) -> Result<(), RemoteError>;

    /// Lets go of what nobody needs once the program has ended: on Windows the input of its console. The console
    /// itself stays, for the programs that are still in it.
    fn release(&self);

    /// Whether its programs' questions stand in the output and wait for an answer of the host. Elsewhere the windows
    /// answer them, as in the original.
    fn asks_the_host(&self) -> bool {
        false
    }
}

/// What the threads of a terminal send.
pub struct TerminalFeed {
    /// Ends with the last output, where the system can tell.
    pub output: mpsc::Receiver<Vec<u8>>,
    pub exited: oneshot::Receiver<TerminalExit>,
    /// The first write that failed after it was taken.
    pub input_failed: oneshot::Receiver<io::Error>,
}

pub struct StartedTerminal {
    pub terminal: Rc<dyn Terminal>,
    pub feed: TerminalFeed,
}

/// Starts terminals. The start itself holds its caller, as node-pty's does.
pub trait TerminalStarter {
    /// # Errors
    /// When there is no terminal.
    fn start(&self, start: TerminalStart<'_>) -> Result<StartedTerminal, StartFailure>;
}

/// How long output may still come once the program has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastOutput {
    /// Until none came for this long. A Windows console stays open, so its output has no end.
    Quiet(Duration),
    /// Until its end, for at most this long.
    End(Duration),
}

impl LastOutput {
    /// What node-pty does on Windows, or elsewhere.
    #[must_use]
    pub const fn of_system(is_windows: bool) -> Self {
        if is_windows {
            Self::Quiet(Duration::from_millis(1_000))
        } else {
            Self::End(Duration::from_millis(200))
        }
    }

    const fn wait(self) -> Duration {
        match self {
            Self::Quiet(wait) | Self::End(wait) => wait,
        }
    }
}

/// Takes what a terminal tells.
pub(super) trait TerminalListener {
    fn printed(&self, text: &str);
    fn input_failed(&self, error: &io::Error);
    /// Where windows read it. No more is read while one of them is too far behind.
    fn windows(&self) -> Option<Arc<TerminalOutput>> {
        None
    }
    /// The last call.
    fn exited(&self, exit: TerminalExit);
}

/// The next output, once no window is too far behind. Dropping it unfinished loses nothing.
async fn next_output(
    output: &mut mpsc::Receiver<Vec<u8>>,
    windows: Option<Arc<TerminalOutput>>,
) -> Option<Vec<u8>> {
    if let Some(windows) = windows {
        windows.room().await;
    }
    output.recv().await
}

/// Passes a terminal's news on until it has ended.
///
/// Nothing is read while `is_paused` says so. A program that has ended is read to its end all the same: the
/// original loses that output, and nobody can want that.
pub(super) async fn follow_terminal(
    feed: TerminalFeed,
    mut is_paused: watch::Receiver<bool>,
    last_output: LastOutput,
    listener: impl TerminalListener,
) {
    let TerminalFeed {
        mut output,
        mut exited,
        mut input_failed,
    } = feed;
    let mut decoder = Utf8Decoder::new();
    let (mut has_ended, mut can_fail, mut can_pause) = (false, true, true);
    let mut exit: Option<(TerminalExit, Instant)> = None;
    let exit = loop {
        // Output that is always there must not keep the limit from being looked at.
        let is_over = |until| matches!(last_output, LastOutput::End(_)) && Instant::now() >= until;
        if let Some((exit, _)) = exit.filter(|(_, until)| has_ended || is_over(*until)) {
            break exit;
        }
        let waits = *is_paused.borrow_and_update() && exit.is_none();
        let windows = listener.windows().filter(|_| exit.is_none());
        let until = exit.map_or_else(Instant::now, |(_, until)| until);
        tokio::select! {
            biased;
            ended = &mut exited, if exit.is_none() => {
                // A terminal always says how it ended.
                let ended = ended.unwrap_or(TerminalExit { code: -1, signal: None });
                exit = Some((ended, Instant::now() + last_output.wait()));
            }
            failed = &mut input_failed, if can_fail => {
                can_fail = false;
                if let Ok(error) = failed {
                    listener.input_failed(&error);
                }
            }
            changed = is_paused.changed(), if can_pause => can_pause = changed.is_ok(),
            chunk = next_output(&mut output, windows), if !has_ended && !waits => match chunk {
                Some(bytes) => {
                    if let (Some((_, until)), LastOutput::Quiet(wait)) = (&mut exit, last_output) {
                        *until = Instant::now() + wait;
                    }
                    let text = decoder.write(&bytes);
                    if !text.is_empty() {
                        listener.printed(&text);
                    }
                    // One thread serves every terminal. A program that prints without end lets a key in another one go
                    // first, after each piece.
                    if !output.is_empty() {
                        yield_now().await;
                    }
                }
                None => has_ended = true,
            },
            () = sleep_until(until), if exit.is_some() => has_ended = true,
        }
    };
    let rest = decoder.end();
    if !rest.is_empty() {
        listener.printed(&rest);
    }
    listener.exited(exit);
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::spawn::testing::{on_local_set, settle};

    #[derive(Clone, Default)]
    struct Heard(Rc<RefCell<Vec<String>>>);

    impl Heard {
        fn take(&self) -> Vec<String> {
            self.0.take()
        }
    }

    impl TerminalListener for Heard {
        fn printed(&self, text: &str) {
            self.0.borrow_mut().push(text.to_owned());
        }

        fn input_failed(&self, error: &io::Error) {
            self.0.borrow_mut().push(format!("failed: {error}"));
        }

        fn exited(&self, exit: TerminalExit) {
            self.0.borrow_mut().push(format!("exit {}", exit.code));
        }
    }

    struct Bench {
        output: Option<mpsc::Sender<Vec<u8>>>,
        exited: Option<oneshot::Sender<TerminalExit>>,
        input_failed: Option<oneshot::Sender<io::Error>>,
        is_paused: watch::Sender<bool>,
        heard: Heard,
    }

    fn follow(last_output: LastOutput) -> Bench {
        let (output, chunks) = mpsc::channel(4);
        let (exited, exit) = oneshot::channel();
        let (input_failed, failure) = oneshot::channel();
        let (is_paused, paused) = watch::channel(false);
        let heard = Heard::default();
        let feed = TerminalFeed {
            output: chunks,
            exited: exit,
            input_failed: failure,
        };
        tokio::task::spawn_local(follow_terminal(feed, paused, last_output, heard.clone()));
        Bench {
            output: Some(output),
            exited: Some(exited),
            input_failed: Some(input_failed),
            is_paused,
            heard,
        }
    }

    impl Bench {
        async fn prints(&self, bytes: &[u8]) {
            self.output
                .as_ref()
                .unwrap()
                .send(bytes.to_vec())
                .await
                .unwrap();
            settle().await;
        }

        async fn exits(&mut self, code: i64) {
            let exit = TerminalExit { code, signal: None };
            self.exited.take().unwrap().send(exit).unwrap();
            settle().await;
        }
    }

    const QUIET: LastOutput = LastOutput::of_system(true);
    const END: LastOutput = LastOutput::of_system(false);

    async fn after(milliseconds: u64) {
        tokio::time::sleep(Duration::from_millis(milliseconds)).await;
        settle().await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_character_in_two_pieces_is_one() {
        on_local_set(async {
            let bench = follow(QUIET);
            let [first, second] = [
                "a\u{e9}".as_bytes()[..2].to_vec(),
                "\u{e9}b".as_bytes()[1..].to_vec(),
            ];
            bench.prints(&first).await;
            bench.prints(&second).await;
            assert_eq!(bench.heard.take(), ["a", "\u{e9}b"]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn on_windows_the_exit_is_told_once_the_output_has_been_quiet_for_a_second() {
        on_local_set(async {
            let mut bench = follow(QUIET);
            bench.exits(3).await;
            after(900).await;
            bench.prints(b"late").await;
            after(900).await;
            assert_eq!(bench.heard.take(), ["late"]);
            after(101).await;
            assert_eq!(bench.heard.take(), ["exit 3"]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn elsewhere_the_exit_is_told_at_the_end_of_the_output_or_after_200_ms() {
        on_local_set(async {
            let mut bench = follow(END);
            bench.exits(0).await;
            bench.prints(b"last").await;
            bench.output.take();
            settle().await;
            assert_eq!(bench.heard.take(), ["last", "exit 0"]);

            // Something it started keeps the terminal open.
            let mut bench = follow(END);
            bench.exits(1).await;
            after(150).await;
            bench.prints(b"still").await;
            assert_eq!(bench.heard.take(), ["still"]);
            after(51).await;
            assert_eq!(bench.heard.take(), ["exit 1"]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn output_without_end_holds_the_exit_up_for_200_ms_and_no_longer() {
        on_local_set(async {
            let mut bench = follow(END);
            bench.exits(0).await;
            let output = bench.output.take().unwrap();
            let printer = tokio::task::spawn_local(async move {
                // The clock goes on and there is output again each time it is looked at.
                while output.send(b"y".to_vec()).await.is_ok() {
                    tokio::time::advance(Duration::from_millis(10)).await;
                }
            });
            printer.await.unwrap();
            let heard = bench.heard.take();
            assert_eq!(heard.last().unwrap(), "exit 0");
            assert!(heard.len() < 40, "{heard:?}");
        })
        .await;
    }

    /// The last bytes of a program can be half a character. They show as the sign for one that could not be read.
    #[tokio::test(start_paused = true)]
    async fn a_character_that_is_cut_off_at_the_end_is_still_shown() {
        on_local_set(async {
            let mut bench = follow(END);
            bench.prints(&"a\u{e9}".as_bytes()[..2]).await;
            bench.output.take();
            bench.exits(0).await;
            assert_eq!(bench.heard.take(), ["a", "\u{fffd}", "exit 0"]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_the_output_is_no_exit() {
        on_local_set(async {
            let mut bench = follow(END);
            bench.output.take();
            after(5_000).await;
            assert_eq!(bench.heard.take(), [""; 0]);
            bench.exits(2).await;
            assert_eq!(bench.heard.take(), ["exit 2"]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_paused_terminal_is_not_read_until_it_goes_on_or_ends() {
        on_local_set(async {
            let mut bench = follow(QUIET);
            bench.is_paused.send(true).unwrap();
            settle().await;
            bench.prints(b"one").await;
            assert_eq!(bench.heard.take(), [""; 0]);
            bench.is_paused.send(false).unwrap();
            settle().await;
            assert_eq!(bench.heard.take(), ["one"]);
            bench.is_paused.send(true).unwrap();
            settle().await;
            bench.prints(b"two").await;
            bench.exits(0).await;
            assert_eq!(bench.heard.take(), ["two"]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_terminal_that_always_has_more_lets_another_one_go_first() {
        on_local_set(async {
            let [flood, other] = [follow(QUIET), follow(QUIET)];
            let output = flood.output.as_ref().unwrap();
            for _ in 0..4 {
                output.send(b"y".to_vec()).await.unwrap();
            }
            other
                .output
                .as_ref()
                .unwrap()
                .send(b"key".to_vec())
                .await
                .unwrap();
            while other.heard.0.borrow().is_empty() {
                yield_now().await;
            }
            assert!(flood.heard.take().len() < 4);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_write_is_told_once() {
        on_local_set(async {
            let mut bench = follow(QUIET);
            let error = io::Error::other("write EAGAIN");
            bench.input_failed.take().unwrap().send(error).unwrap();
            settle().await;
            bench.prints(b"on").await;
            assert_eq!(bench.heard.take(), ["failed: write EAGAIN", "on"]);
        })
        .await;
    }
}
