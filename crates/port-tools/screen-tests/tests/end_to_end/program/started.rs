//! A process that this program started, and ends.
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kangentic_run_guard::TestBox;

/// How much of its words is kept for a failure.
const KEPT: usize = 4_000;

/// Whether this process of the test container runs. One that has ended keeps its number until somebody asks how, and that is no running one.
pub fn is_running(process: u32) -> bool {
    let about = std::fs::read_to_string(format!("/proc/{process}/stat")).unwrap_or_default();
    // Its name stands in brackets, and can have some of its own.
    let state = about.rsplit_once(')').map(|(_, rest)| rest.trim_start());
    state.is_some_and(|state| !state.starts_with(['Z', 'X']))
}

pub struct Started {
    child: Child,
    input: Option<ChildStdin>,
    said: Arc<Mutex<String>>,
}

/// Reads each line of a stream until it ends.
fn read(
    stream: impl Read + Send + 'static,
    said: &Arc<Mutex<String>>,
    hear: impl Fn(String) + Send + 'static,
) {
    let said = Arc::clone(said);
    std::thread::spawn(move || {
        for line in BufReader::new(stream).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line).trim_end().to_owned();
            let mut said = said.lock().unwrap_or_else(PoisonError::into_inner);
            said.push_str(&line);
            said.push('\n');
            let too_much = said.len().saturating_sub(KEPT);
            let start = (too_much..=said.len()).find(|place| said.is_char_boundary(*place));
            said.drain(..start.unwrap_or_default());
            drop(said);
            hear(line);
        }
    });
}

impl Started {
    /// Starts it in the test container. `hear` gets each line that it prints, on a thread of its own.
    pub fn new(
        _: TestBox,
        command: &mut Command,
        hear: impl Fn(String) + Clone + Send + 'static,
    ) -> Result<Self, String> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| {
            format!("{} did not start: {error}", command.get_program().display())
        })?;
        let said = Arc::default();
        if let Some(stream) = child.stdout.take() {
            read(stream, &said, hear.clone());
        }
        if let Some(stream) = child.stderr.take() {
            read(stream, &said, hear);
        }
        let input = child.stdin.take();
        Ok(Self { child, input, said })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// The last of what it printed.
    pub fn said(&self) -> String {
        self.said
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The code it ended with. Nothing while it runs, or when a signal ended it.
    pub fn code(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten()?.code()
    }

    pub fn has_ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// Writes a line to it. One that has ended hears nothing any more, and nobody waits for an answer.
    pub fn tell(&mut self, line: &str) {
        if let Some(input) = &mut self.input {
            let _ = writeln!(input, "{line}");
        }
    }

    pub fn close_input(&mut self) {
        self.input = None;
    }

    /// Waits until it has ended by itself, and ends it when it has not in this time.
    pub fn wait_or_end(&mut self, limit: Duration) {
        let end = Instant::now() + limit;
        while !self.has_ended() {
            if Instant::now() > end {
                eprintln!(
                    "process {} did not end in {} ms, so it was ended",
                    self.id(),
                    limit.as_millis()
                );
                // It can end by itself at this moment, and that is what this wants.
                let _ = self.child.kill();
                let _ = self.child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        self.wait_or_end(Duration::ZERO);
    }
}
