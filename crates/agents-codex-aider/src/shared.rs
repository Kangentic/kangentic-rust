//! Small things both adapters need.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::FutureExt;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::{Platform, SharedAnswer};

/// Nothing here panics while it holds a lock and leaves half a change.
pub(crate) fn locked<Held: ?Sized>(mutex: &Mutex<Held>) -> MutexGuard<'_, Held> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One lock for each key somebody works on.
#[derive(Debug, Default)]
pub(crate) struct Turns(Mutex<HashMap<String, Arc<Mutex<()>>>>);

impl Turns {
    /// Waits until nobody else works on `key`, then does the work.
    pub(crate) fn take<Answer>(&self, key: &str, work: impl FnOnce() -> Answer) -> Answer {
        let turn = Arc::clone(locked(&self.0).entry(key.to_owned()).or_default());
        let answer = {
            let _turn = locked(&turn);
            work()
        };
        let mut turns = locked(&self.0);
        // Only this call and the map hold it, so nobody waits.
        if Arc::strong_count(&turn) == 2 {
            turns.remove(key);
        }
        answer
    }
}

/// `readdirSync(folder)`: by their bytes on macOS and Linux, and as the disk has them on Windows.
pub(crate) fn names_in_order(
    files: &(impl Files + ?Sized),
    platform: Platform,
    folder: &str,
) -> io::Result<Vec<String>> {
    let mut names = files.names_in(folder)?;
    if !platform.is_windows() {
        names.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    }
    Ok(names)
}

/// Starts the work, which goes on when nobody waits for it. Has to be called inside a tokio runtime.
pub(crate) fn share<Answer: Clone + Send + Sync + 'static>(
    work: impl Future<Output = Answer> + Send + 'static,
) -> SharedAnswer<Answer> {
    let answer = work.boxed().shared();
    tokio::spawn(answer.clone());
    answer
}

/// `text.split(/\r?\n/)`
pub(crate) fn lines_of(text: &str) -> impl Iterator<Item = &str> {
    let mut lines = text.split('\n').peekable();
    std::iter::from_fn(move || {
        let line = lines.next()?;
        // The last piece has no line end, so a `\r` there is text.
        if lines.peek().is_none() {
            return Some(line);
        }
        Some(line.strip_suffix('\r').unwrap_or(line))
    })
}

/// A text that is there and not empty: what `if (text)` lets through.
pub(crate) fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// A pattern of the original, made once.
macro_rules! js_regex {
    ($source:expr) => {
        js_regex!($source, "")
    };
    ($source:expr, $flags:expr) => {{
        static PATTERN: std::sync::LazyLock<kangentic_agent_common::js_regex::JsRegex> =
            std::sync::LazyLock::new(|| kangentic_agent_common::js_regex::JsRegex::new($source, $flags));
        &*PATTERN
    }};
}
pub(crate) use js_regex;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines_as_the_pattern_does() {
        let lines = |text| lines_of(text).collect::<Vec<_>>();
        assert_eq!(lines("a\r\nb\n\r\nc\r"), ["a", "b", "", "c\r"]);
        assert_eq!(lines("a\r\r\n"), ["a\r", ""]);
        assert_eq!(lines(""), [""]);
    }
}
