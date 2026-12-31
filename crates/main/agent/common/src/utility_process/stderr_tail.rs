//! `stderr-tail.ts`: the last of what a worker printed, kept to explain why it died.

use std::io::Write as _;
use std::mem;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::oneshot;

use crate::js_regex::either_case;
use crate::text_decoder::Utf8Decoder;
use crate::{Platform, lock};
use kangentic_shared_domain::js;
use kangentic_shared_types::text_enum;

text_enum! {
    /// What a worker's input or output is connected to.
    pub enum StdioMode {
        Pipe = "pipe",
        Ignore = "ignore",
        Inherit = "inherit",
    }
}

/// `UTILITY_PROCESS_STDIO`: a worker's stdin, stdout and stderr.
pub const UTILITY_PROCESS_STDIO: [StdioMode; 3] =
    [StdioMode::Ignore, StdioMode::Ignore, StdioMode::Pipe];

/// How much of a worker's stderr is kept unless a caller says otherwise.
pub const DEFAULT_STDERR_TAIL_BYTES: usize = 8 * 1024;

/// What the watchdog writes when a loop did not turn.
pub const EVENT_LOOP_HELD_PHRASE: &str = "event loop held";

/// What the watchdog writes when the process itself did not run.
pub const PROCESS_NOT_SCHEDULED_PHRASE: &str = "process not scheduled for";

/// How many of those lines are kept, so that they do not push the others out.
pub const NOT_SCHEDULED_LINES_KEPT: usize = 4;

/// `StderrSource`
pub trait StderrSource: Send + Sync {
    /// The text so far, without the home folder and without the spaces at its end.
    fn snapshot(&self) -> String;

    /// Ends when nothing more will arrive, or after the time given. `None` when that is already so.
    fn when_drained(&self, _timeout: Duration) -> Option<BoxFuture<'static, ()>> {
        None
    }
}

/// `StderrTail`. A clone is the same tail.
#[derive(Clone)]
pub struct StderrTail {
    state: Arc<Mutex<State>>,
    home: Option<Arc<PathPattern>>,
}

struct State {
    max_bytes: usize,
    decoder: Utf8Decoder,
    text: String,
    watchdog_lines_dropped: usize,
    not_scheduled_lines_dropped: usize,
    stream_open: bool,
    drain_waiters: Vec<oneshot::Sender<()>>,
}

impl StderrTail {
    /// A tail of [`DEFAULT_STDERR_TAIL_BYTES`] that takes the home folder out of what it gives.
    #[must_use]
    pub fn new(home_directory: &str, platform: Platform) -> Self {
        Self::with_budget(
            DEFAULT_STDERR_TAIL_BYTES,
            home_directory,
            platform.is_windows(),
        )
    }

    /// `new StderrTail(maxBytes, homeDirectory, caseInsensitiveHome)`
    #[must_use]
    pub fn with_budget(
        max_bytes: usize,
        home_directory: &str,
        case_insensitive_home: bool,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                max_bytes,
                decoder: Utf8Decoder::new(),
                text: String::new(),
                watchdog_lines_dropped: 0,
                not_scheduled_lines_dropped: 0,
                stream_open: false,
                drain_waiters: Vec::new(),
            })),
            home: path_pattern(home_directory, case_insensitive_home).map(Arc::new),
        }
    }

    /// `append(chunk)` for bytes. A character split over two chunks arrives whole.
    pub fn append(&self, chunk: &[u8]) {
        let mut state = lock(&self.state);
        let decoded = state.decoder.write(chunk);
        state.append(&decoded);
    }

    /// `append(chunk)` for text.
    pub fn append_text(&self, chunk: &str) {
        lock(&self.state).append(chunk);
    }

    /// `markStreamOpen()`
    pub fn mark_stream_open(&self) {
        lock(&self.state).stream_open = true;
    }

    /// `markStreamEnded()`
    pub fn mark_stream_ended(&self) {
        let mut state = lock(&self.state);
        if !state.stream_open {
            return;
        }
        state.stream_open = false;
        let remainder = state.decoder.end();
        if !remainder.is_empty() {
            state.text.push_str(&remainder);
            state.trim_to_budget();
        }
        for waiter in mem::take(&mut state.drain_waiters) {
            // A caller that stopped waiting is no concern of the stream.
            let _ = waiter.send(());
        }
    }

    /// `watchdogLineCount()`: those in the text that is kept.
    #[must_use]
    pub fn watchdog_line_count(&self) -> usize {
        watchdog_line_count(&lock(&self.state).text)
    }

    /// `watchdogLinesSeen()`: those that ever arrived, so that it never goes down.
    #[must_use]
    pub fn watchdog_lines_seen(&self) -> usize {
        let state = lock(&self.state);
        state.watchdog_lines_dropped + watchdog_line_count(&state.text)
    }

    /// `notScheduledLinesSeen()`
    #[must_use]
    pub fn not_scheduled_lines_seen(&self) -> usize {
        let state = lock(&self.state);
        state.not_scheduled_lines_dropped + not_scheduled_line_count(&state.text)
    }

    /// `clear()`
    pub fn clear(&self) {
        let mut state = lock(&self.state);
        state.watchdog_lines_dropped += watchdog_line_count(&state.text);
        state.not_scheduled_lines_dropped += not_scheduled_line_count(&state.text);
        state.text.clear();
    }
}

impl StderrSource for StderrTail {
    fn snapshot(&self) -> String {
        let text = lock(&self.state).text.clone();
        let redacted = match &self.home {
            Some(home) => home.replace_all(&text, "~"),
            None => text,
        };
        redacted.trim_end_matches(js::is_space).to_owned()
    }

    /// Has to be called inside a tokio runtime while the stream is open.
    fn when_drained(&self, timeout: Duration) -> Option<BoxFuture<'static, ()>> {
        let mut state = lock(&self.state);
        if !state.stream_open {
            return None;
        }
        state.drain_waiters.retain(|waiter| !waiter.is_closed());
        let (release, released) = oneshot::channel();
        state.drain_waiters.push(release);
        // Made here and not in the future, so that the time starts now.
        let bound = tokio::time::sleep(timeout);
        Some(
            async move {
                tokio::select! {
                    _ = released => {}
                    () = bound => {}
                }
            }
            .boxed(),
        )
    }
}

impl State {
    fn append(&mut self, decoded: &str) {
        self.text.push_str(decoded);
        self.collapse_not_scheduled_lines();
        self.trim_to_budget();
    }

    fn collapse_not_scheduled_lines(&mut self) {
        if not_scheduled_line_count(&self.text) <= NOT_SCHEDULED_LINES_KEPT {
            return;
        }
        let Some(last_break) = self.text.rfind('\n') else {
            return;
        };
        let (complete, unfinished) = self.text.split_at(last_break + 1);
        let mut to_drop =
            not_scheduled_line_count(complete).saturating_sub(NOT_SCHEDULED_LINES_KEPT);
        if to_drop == 0 {
            return;
        }
        let mut dropped = 0;
        let kept: Vec<&str> = complete
            .split('\n')
            .filter(|line| {
                let drop = to_drop > 0 && line.contains(PROCESS_NOT_SCHEDULED_PHRASE);
                if drop {
                    to_drop -= 1;
                    dropped += not_scheduled_line_count(line);
                }
                !drop
            })
            .collect();
        self.text = kept.join("\n") + unfinished;
        self.not_scheduled_lines_dropped += dropped;
    }

    /// Whole lines go first. A single line over the budget keeps its newest characters.
    fn trim_to_budget(&mut self) {
        if self.text.len() <= self.max_bytes {
            return;
        }
        let mut start = 0;
        while self.text.len() - start > self.max_bytes {
            let rest = &self.text[start..];
            start = match rest.find('\n') {
                Some(line_break) if line_break + 1 < rest.len() => start + line_break + 1,
                _ => self
                    .text
                    .ceil_char_boundary(self.text.len() - self.max_bytes),
            };
        }
        let watchdog_lines = watchdog_line_count(&self.text);
        let not_scheduled_lines = not_scheduled_line_count(&self.text);
        self.text.drain(..start);
        self.watchdog_lines_dropped += watchdog_lines - watchdog_line_count(&self.text);
        self.not_scheduled_lines_dropped +=
            not_scheduled_lines - not_scheduled_line_count(&self.text);
    }
}

/// `trimTrailingSeparators(path)`
#[must_use]
pub fn trim_trailing_separators(raw_path: &str) -> &str {
    raw_path.trim_end_matches(['\\', '/'])
}

/// Finds one folder in a text, in every way a program may spell it.
#[derive(Debug, Clone)]
pub struct PathPattern(fancy_regex::Regex);

impl PathPattern {
    /// `text.replace(pattern, replacement)`. The replacement is plain text.
    #[must_use]
    pub fn replace_all(&self, text: &str, replacement: &str) -> String {
        match self
            .0
            .try_replacen(text, 0, fancy_regex::NoExpand(replacement))
        {
            Ok(replaced) => replaced.into_owned(),
            // Only a pattern that runs out of memory ends here. The text may hold the folder, so none of it
            // is given.
            Err(_) => replacement.to_owned(),
        }
    }
}

/// Between two folders: either separator, plain or percent-encoded.
const SEPARATOR_PATTERN: &str = r"(?:[\\/]|%2[Ff]|%5[Cc])+";

/// `pathPattern(path, caseInsensitive)`: `None` for a path of nothing but separators.
#[must_use]
pub fn path_pattern(path_to_redact: &str, case_insensitive: bool) -> Option<PathPattern> {
    let trimmed = trim_trailing_separators(path_to_redact);
    if trimmed.is_empty() {
        return None;
    }
    let mut source = String::new();
    let mut after_separator = false;
    for character in trimmed.chars() {
        if matches!(character, '\\' | '/') {
            if !after_separator {
                source.push_str(SEPARATOR_PATTERN);
            }
            after_separator = true;
        } else {
            source.push_str(&character_pattern(character, case_insensitive));
            after_separator = false;
        }
    }
    source.push_str("(?![A-Za-z0-9_-])");
    // The original has no limit on how long it tries.
    let pattern = fancy_regex::RegexBuilder::new(&source)
        .backtrack_limit(usize::MAX)
        .build();
    #[expect(
        clippy::expect_used,
        reason = "every character is escaped, and the tests give it the odd ones"
    )]
    Some(PathPattern(
        pattern.expect("an escaped path is a valid pattern"),
    ))
}

/// One character as itself or as a URL or a form spells it.
fn character_pattern(character: char, case_insensitive: bool) -> String {
    let spellings = if case_insensitive {
        either_case(character)
    } else {
        vec![character]
    };
    let mut literal = String::new();
    for spelling in &spellings {
        if !literal.is_empty() {
            literal.push('|');
        }
        literal.push_str(&fancy_regex::escape(&spelling.to_string()));
    }
    if character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-') {
        return if spellings.len() == 1 {
            literal
        } else {
            format!("(?:{literal})")
        };
    }
    let mut encoded = String::new();
    for byte in character.to_string().bytes() {
        encoded.push('%');
        for digit in format!("{byte:02X}").chars() {
            if digit.is_ascii_digit() {
                encoded.push(digit);
            } else {
                encoded.extend(['[', digit, digit.to_ascii_lowercase(), ']']);
            }
        }
    }
    let form_space = if character == ' ' { r"|\+" } else { "" };
    format!("(?:{literal}|{encoded}{form_space})")
}

/// `redactHomeDirectory(text, homeDirectory, caseInsensitive)`
#[must_use]
pub fn redact_home_directory(text: &str, home_directory: &str, case_insensitive: bool) -> String {
    match path_pattern(home_directory, case_insensitive) {
        Some(pattern) if !text.is_empty() => pattern.replace_all(text, "~"),
        _ => text.to_owned(),
    }
}

/// The length [`summarize_stderr_tail`] is asked for where the original leaves it out.
pub const STDERR_SUMMARY_LENGTH: usize = 160;

/// `summarizeStderrTail(tail, maxLength)`: the first line that names an error, or else the first line.
#[must_use]
pub fn summarize_stderr_tail(tail: &str, max_length: usize) -> Option<String> {
    let lines = || {
        tail.split('\n')
            .map(js::trim)
            .filter(|line| !line.is_empty())
    };
    let chosen = lines()
        .find(|line| line.to_ascii_lowercase().contains("error"))
        .or_else(|| lines().next())?;
    Some(if js::length(chosen) > max_length {
        format!(
            "{}...",
            js::first_units(chosen, max_length.saturating_sub(3))
        )
    } else {
        chosen.to_owned()
    })
}

/// `notScheduledLineCount(tail)`
#[must_use]
pub fn not_scheduled_line_count(tail: &str) -> usize {
    tail.matches(PROCESS_NOT_SCHEDULED_PHRASE).count()
}

/// `watchdogLineCount(tail)`
#[must_use]
pub fn watchdog_line_count(tail: &str) -> usize {
    tail.matches(EVENT_LOOP_HELD_PHRASE).count()
}

/// `watchdogLine(tail)`: the newest line that names a held loop.
#[must_use]
pub fn watchdog_line(tail: &str) -> Option<&str> {
    tail.rsplit('\n')
        .find(|line| line.contains(EVENT_LOOP_HELD_PHRASE))
        .map(js::trim)
}

/// `captureWorkerStderr(child, tail, passThrough)`: reads the worker's stderr into the tail until it ends, on
/// a task of its own. With `pass_through` this process prints it too.
pub fn capture_worker_stderr(
    stderr: Option<impl AsyncRead + Send + Unpin + 'static>,
    tail: &StderrTail,
    pass_through: bool,
) {
    let Some(mut stream) = stderr else {
        return;
    };
    tail.mark_stream_open();
    let tail = tail.clone();
    tokio::spawn(async move {
        let mut buffer = vec![0; 8 * 1024];
        // A pipe that breaks ends here as well: whoever waits for the process owns its death.
        while let Ok(count @ 1..) = stream.read(&mut buffer).await {
            tail.append(&buffer[..count]);
            if pass_through {
                // This process's own stderr may be gone.
                let _ = std::io::stderr().write_all(&buffer[..count]);
            }
        }
        tail.mark_stream_ended();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use tokio::io::AsyncWriteExt;

    #[test]
    fn takes_the_home_folder_out_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "redact-home-directory") {
            let (text, home): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&redact_home_directory(&text, &home, case.argument(2)));
        }
    }

    #[test]
    fn reads_a_tail_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "read-stderr-tail") {
            let tail: String = case.argument(0);
            case.assert_returns(&(
                summarize_stderr_tail(&tail, STDERR_SUMMARY_LENGTH),
                summarize_stderr_tail(&tail, case.argument(1)),
                watchdog_line(&tail),
                watchdog_line_count(&tail),
                not_scheduled_line_count(&tail),
            ));
        }
    }

    #[test]
    fn keeps_and_counts_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "stderr-tail") {
            let tail = StderrTail::with_budget(case.argument(0), "/home/dev", false);
            let steps: Vec<Option<Vec<u8>>> = case.argument(1);
            let after: Vec<_> = steps
                .iter()
                .map(|step| {
                    match step {
                        Some(chunk) => tail.append(chunk),
                        None => tail.clear(),
                    }
                    (
                        tail.snapshot(),
                        tail.watchdog_line_count(),
                        tail.watchdog_lines_seen(),
                        tail.not_scheduled_lines_seen(),
                    )
                })
                .collect();
            case.assert_returns(&after);
        }
    }

    #[test]
    fn never_mixes_an_inherited_output_with_a_real_one() {
        use StdioMode::{Ignore, Pipe};
        assert_eq!(UTILITY_PROCESS_STDIO, [Ignore, Ignore, Pipe]);
    }

    fn tail() -> StderrTail {
        StderrTail::new("/home/dev", Platform::Linux)
    }

    #[tokio::test]
    async fn waits_for_nothing_without_a_stream() {
        let tail = tail();
        capture_worker_stderr(None::<tokio::io::Empty>, &tail, false);
        assert!(tail.when_drained(Duration::from_millis(500)).is_none());
    }

    #[tokio::test]
    async fn ends_the_wait_with_the_stream_and_has_the_text_that_came_late() {
        let (mut worker, stderr) = tokio::io::duplex(64);
        let tail = tail();
        capture_worker_stderr(Some(stderr), &tail, false);
        let drained = tail.when_drained(Duration::from_secs(60)).unwrap();
        // The last character is cut, and the original shows it as one it could not read.
        worker
            .write_all(b"Error: the worker died\ncaf\xC3")
            .await
            .unwrap();
        drop(worker);
        drained.await;
        assert_eq!(tail.snapshot(), "Error: the worker died\ncaf\u{FFFD}");
        assert!(tail.when_drained(Duration::from_millis(500)).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn ends_the_wait_at_the_bound_when_the_stream_never_does() {
        let (_worker, stderr) = tokio::io::duplex(64);
        let tail = tail();
        capture_worker_stderr(Some(stderr), &tail, false);
        let started = tokio::time::Instant::now();
        tail.when_drained(Duration::from_millis(500)).unwrap().await;
        assert_eq!(started.elapsed(), Duration::from_millis(500));
        assert!(tail.when_drained(Duration::from_millis(500)).is_some());
    }

    #[test]
    fn keeps_a_cut_character_when_a_stream_that_was_never_opened_is_said_to_end() {
        let tail = tail();
        tail.append(b"caf\xC3");
        tail.mark_stream_ended();
        tail.append(b"\xA9");
        assert_eq!(tail.snapshot(), "caf\u{e9}");
    }

    /// Set for the copy of this test program that does the printing.
    const PRINT: &str = "KANGENTIC_TEST_PRINTS_STDERR";

    // runs-here: It starts this test program again, which prints one line and ends.
    #[test]
    fn prints_what_the_worker_said_too_when_it_is_passed_through() {
        if std::env::var_os(PRINT).is_some() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            runtime.block_on(async {
                let (mut worker, stderr) = tokio::io::duplex(64);
                let tail = tail();
                capture_worker_stderr(Some(stderr), &tail, true);
                let drained = tail.when_drained(Duration::from_secs(30)).unwrap();
                worker.write_all(b"a line of the worker\n").await.unwrap();
                drop(worker);
                drained.await;
            });
            return;
        }
        let (_, module) = module_path!().split_once("::").unwrap();
        let name = format!("{module}::prints_what_the_worker_said_too_when_it_is_passed_through");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name.as_str(), "--exact", "--nocapture", "--test-threads=1"])
            .env(PRINT, "1")
            .output()
            .unwrap();
        let printed = String::from_utf8_lossy(&output.stderr);
        assert!(printed.contains("a line of the worker"), "{printed}");
    }
}
