//! Small things both adapters need.

use std::sync::{Mutex, MutexGuard, PoisonError};

use futures_util::FutureExt;
use kangentic_agent_common::SharedAnswer;

/// Nothing here panics while it holds a lock and leaves half a change.
pub(crate) fn locked<Held: ?Sized>(mutex: &Mutex<Held>) -> MutexGuard<'_, Held> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
