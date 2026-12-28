//! What each session printed, as plain text for its project's database.
//!
//! What a full-screen program draws on the alternate screen is left out. It repaints, and its text would be
//! stored over and over.

use std::borrow::Cow;
use std::collections::HashMap;
use std::error::Error;
use std::ops::Range;

use indexmap::IndexMap;
use kangentic_shared_domain::terminal::{
    carry_for_partial_escape, strip_ansi_escapes, trailing_partial_escape,
};

use crate::text::CountedText;

/// How long text may wait before it is stored.
pub const FLUSH_INTERVAL_MS: i64 = 30_000;
/// Waiting text that is stored at once, in UTF-16 units.
pub const MAX_PENDING_UNITS: usize = 64 * 1024;

/// Where transcripts go.
pub trait TranscriptStore {
    type Error: Error;

    /// The project of a session that keeps a transcript. It is asked again with each output until it
    /// answers.
    fn project_of(&self, session_id: &str) -> Option<String>;

    /// Gets the project's store ready. False when it has none, and then the text is dropped.
    fn open(&mut self, project_id: &str) -> Result<bool, Self::Error>;

    fn append(&mut self, project_id: &str, session_id: &str, text: &str)
    -> Result<(), Self::Error>;

    /// Text was lost. This is where the failure is reported.
    fn flush_failed(&mut self, error: &Self::Error);
}

/// The part of `data` that went to the normal screen, and whether it ends on the alternate one.
#[must_use]
pub fn filter_alt_screen_content(data: &str, starts_in_alt_screen: bool) -> (String, bool) {
    let (content, in_alt_screen) = normal_screen_content(data, starts_in_alt_screen);
    (content.into_owned(), in_alt_screen)
}

/// The next code that enters the alternate screen or leaves it: where it is, and whether it enters.
fn next_screen_switch(data: &str) -> Option<(Range<usize>, bool)> {
    const START: &str = "\x1b[?";
    let mut from = 0;
    loop {
        let start = from + data[from..].find(START)?;
        from = start + START.len();
        let numbers = ["1049", "1047", "47"];
        let Some(action) = numbers
            .iter()
            .find_map(|number| data[from..].strip_prefix(number))
        else {
            continue;
        };
        if action.starts_with(['h', 'l']) {
            let end = data.len() - action.len() + 1;
            return Some((start..end, action.starts_with('h')));
        }
    }
}

fn normal_screen_content(data: &str, starts_in_alt_screen: bool) -> (Cow<'_, str>, bool) {
    let mut switch = next_screen_switch(data);
    if switch.is_none() {
        let content = if starts_in_alt_screen { "" } else { data };
        return (Cow::Borrowed(content), starts_in_alt_screen);
    }
    let mut content = String::new();
    let mut in_alt_screen = starts_in_alt_screen;
    let mut rest = data;
    while let Some((place, enters)) = switch {
        if !in_alt_screen {
            content.push_str(&rest[..place.start]);
        }
        in_alt_screen = enters;
        rest = &rest[place.end..];
        switch = next_screen_switch(rest);
    }
    if !in_alt_screen {
        content.push_str(rest);
    }
    (Cow::Owned(content), in_alt_screen)
}

#[derive(Debug, Default)]
struct Reading {
    project_id: Option<String>,
    in_alt_screen: bool,
    /// The start of an escape code the last output broke off in.
    partial_escape: String,
}

#[derive(Debug, Default)]
struct Waiting {
    text: CountedText,
    /// The time, and the place of this timer among all that were set.
    flush_at: Option<(i64, u64)>,
}

/// Gathers each session's text and stores it now and then.
#[derive(Debug)]
pub struct TranscriptWriter<S> {
    store: S,
    readings: HashMap<String, Reading>,
    /// In the order the sessions first had text, which is the order [`Self::flush_all`] stores them in.
    waiting: IndexMap<String, Waiting>,
    timers_set: u64,
    has_logged_failure: bool,
}

impl<S: TranscriptStore> TranscriptWriter<S> {
    pub fn new(store: S) -> Self {
        Self {
            store,
            readings: HashMap::new(),
            waiting: IndexMap::new(),
            timers_set: 0,
            has_logged_failure: false,
        }
    }

    pub const fn store_mut(&mut self) -> &mut S {
        &mut self.store
    }

    pub fn on_data(&mut self, session_id: &str, data: &str, now_ms: i64) {
        if !self.readings.contains_key(session_id) {
            self.readings
                .insert(session_id.to_owned(), Reading::default());
        }
        let Some(reading) = self.readings.get_mut(session_id) else {
            return;
        };
        if reading.project_id.is_none() {
            reading.project_id = self
                .store
                .project_of(session_id)
                .filter(|id| !id.is_empty());
        }
        let (content, in_alt_screen) = normal_screen_content(data, reading.in_alt_screen);
        reading.in_alt_screen = in_alt_screen;
        if content.is_empty() {
            return;
        }
        let held = match std::mem::take(&mut reading.partial_escape) {
            partial if partial.is_empty() => content,
            partial => Cow::Owned(partial + &content),
        };
        let partial = trailing_partial_escape(&held);
        reading.partial_escape = carry_for_partial_escape(partial);
        let text = strip_ansi_escapes(&held[..held.len() - partial.len()]);
        if text.is_empty() {
            return;
        }
        if !self.waiting.contains_key(session_id) {
            self.waiting
                .insert(session_id.to_owned(), Waiting::default());
        }
        let Some(waiting) = self.waiting.get_mut(session_id) else {
            return;
        };
        waiting.text.push(&text);
        if waiting.text.units() >= MAX_PENDING_UNITS {
            self.flush(session_id);
        } else if waiting.flush_at.is_none() {
            waiting.flush_at = Some((now_ms + FLUSH_INTERVAL_MS, self.timers_set));
            self.timers_set += 1;
        }
    }

    /// When [`Self::flush_due`] next has something to do.
    #[must_use]
    pub fn next_flush_at(&self) -> Option<i64> {
        let timers = self.waiting.values().filter_map(|waiting| waiting.flush_at);
        timers.map(|(at_ms, _)| at_ms).min()
    }

    /// Stores what has waited long enough, the oldest first.
    pub fn flush_due(&mut self, now_ms: i64) {
        let mut due: Vec<((i64, u64), String)> = self
            .waiting
            .iter()
            .filter_map(|(id, waiting)| {
                Some((
                    waiting.flush_at.filter(|(at_ms, _)| *at_ms <= now_ms)?,
                    id.clone(),
                ))
            })
            .collect();
        due.sort_unstable_by_key(|(timer, _)| *timer);
        for (_, session_id) in due {
            self.flush(&session_id);
        }
    }

    /// Stores what waits for the session. Text with no project, or no store, is dropped, as is text the
    /// store refuses.
    pub fn flush(&mut self, session_id: &str) {
        let Some(waiting) = self.waiting.get_mut(session_id) else {
            return;
        };
        waiting.flush_at = None;
        let text = waiting.text.take();
        if text.is_empty() {
            return;
        }
        let reading = self.readings.get(session_id);
        let Some(project_id) = reading.and_then(|reading| reading.project_id.as_deref()) else {
            return;
        };
        if let Err(error) = Self::store_text(&mut self.store, project_id, session_id, &text) {
            if !self.has_logged_failure {
                self.has_logged_failure = true;
                let session = session_id.chars().take(8).collect::<String>();
                tracing::error!(session, %error, "[TranscriptWriter] Failed to flush a transcript");
            }
            self.store.flush_failed(&error);
        }
    }

    /// Stores what waits for every session.
    pub fn flush_all(&mut self) {
        let session_ids: Vec<String> = self.waiting.keys().cloned().collect();
        for session_id in session_ids {
            self.flush(&session_id);
        }
    }

    /// Stores what waits for the session, and forgets it.
    pub fn remove(&mut self, session_id: &str) {
        self.flush(session_id);
        self.waiting.shift_remove(session_id);
        self.readings.remove(session_id);
    }

    fn store_text(
        store: &mut S,
        project_id: &str,
        session_id: &str,
        text: &str,
    ) -> Result<(), S::Error> {
        let is_open =
            tracing::trace_span!("transcript:open").in_scope(|| store.open(project_id))?;
        if !is_open {
            return Ok(());
        }
        tracing::trace_span!("transcript:flush")
            .in_scope(|| store.append(project_id, session_id, text))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use proptest::prelude::*;
    use regex::Regex;

    use super::filter_alt_screen_content;
    use crate::text::pattern;

    /// The pattern of the original.
    static SCREEN_SWITCH: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\x1b\[\?(?:1049|1047|47)([hl])"));

    fn filter_by_pattern(data: &str, mut in_alt_screen: bool) -> (String, bool) {
        let mut content = String::new();
        let mut from = 0;
        for switch in SCREEN_SWITCH.captures_iter(data) {
            let place = switch.get(0).unwrap();
            if !in_alt_screen {
                content.push_str(&data[from..place.start()]);
            }
            in_alt_screen = &switch[1] == "h";
            from = place.end();
        }
        if !in_alt_screen {
            content.push_str(&data[from..]);
        }
        (content, in_alt_screen)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(5_000))]

        #[test]
        fn leaves_out_the_alternate_screen_as_the_pattern_does(
            pieces in prop::collection::vec(prop::sample::select(vec![
                "\x1b[?", "\x1b", "[", "?", "1049", "1047", "47", "10", "h", "l", "a", "é", "\x1b[?1049h", "\x1b[?47l",
            ]), 0..16),
            starts_in_alt_screen: bool,
        ) {
            let data = pieces.concat();
            prop_assert_eq!(
                filter_alt_screen_content(&data, starts_in_alt_screen),
                filter_by_pattern(&data, starts_in_alt_screen)
            );
        }
    }
}
