//! Holds back what came before in this run. One failure a thousand times is one report, and one more that has the count.

use std::collections::HashMap;

use kangentic_crash_reports::Repeats;
use sentry::protocol::{Event, Level};
use uuid::Uuid;

/// So many reports of one run are sent. After them comes one that says so, and its count says how many there were.
const MOST_REPORTS: usize = 100;
const TOO_MANY: &str = "More failures than this were not sent in this run";

/// What to do with a report.
#[derive(Debug)]
pub enum Verdict {
    Send(Box<Event<'static>>),
    /// It came before. This one says how often, and goes with the next start, over the count from before.
    Keep(Box<Event<'static>>),
    Nothing,
}

/// One for each run.
#[derive(Default)]
pub struct Flood {
    seen: HashMap<String, Again>,
    /// The report that says there were too many.
    rest: Option<Again>,
}

struct Again {
    first: Box<Event<'static>>,
    repeats: Repeats,
}

impl Again {
    fn new(first: &Event<'static>) -> Self {
        let mut first = Box::new(first.clone());
        first.event_id = Uuid::new_v4();
        Self {
            first,
            repeats: Repeats::default(),
        }
    }

    fn with(&self, count: u64) -> Box<Event<'static>> {
        let mut event = self.first.clone();
        event.tags.insert("repeated".to_owned(), count.to_string());
        event
    }

    fn came(&mut self) -> Verdict {
        let count = self.repeats.again();
        count.map_or(Verdict::Nothing, |count| Verdict::Keep(self.with(count)))
    }
}

impl Flood {
    /// `is_one_of_many`: whether it may be counted with others like it. Of an earlier run each counts for itself, so that two
    /// starts that crashed are two crashes.
    pub fn judge(&mut self, event: Event<'static>, is_one_of_many: bool) -> Verdict {
        let key = if is_one_of_many {
            key(&event)
        } else {
            event.event_id.to_string()
        };
        if let Some(again) = self.seen.get_mut(&key) {
            return again.came();
        }
        if self.seen.len() < MOST_REPORTS {
            self.seen.insert(key, Again::new(&event));
            return Verdict::Send(Box::new(event));
        }
        if let Some(rest) = &mut self.rest {
            return rest.came();
        }
        let last = Event {
            level: Level::Warning,
            message: Some(TOO_MANY.to_owned()),
            release: event.release,
            environment: event.environment,
            user: event.user,
            ..Event::new()
        };
        self.rest = Some(Again::new(&last));
        Verdict::Send(Box::new(last))
    }

    /// The counts at the end of the run that are not written yet.
    pub fn last(&mut self) -> Vec<Event<'static>> {
        let all = self.seen.values_mut().chain(&mut self.rest);
        all.filter_map(|again| again.repeats.last().map(|count| *again.with(count)))
            .collect()
    }
}

/// What makes two reports the same: who, how bad, which words and which place.
fn key(event: &Event<'static>) -> String {
    let exceptions = event.exception.values.iter().map(|exception| {
        let frames = exception.stacktrace.iter().flat_map(|stack| &stack.frames);
        let place = frames
            .last()
            .map(|frame| (&frame.filename, frame.lineno, frame.instruction_addr));
        format!("{} {:?} {place:?}", exception.ty, exception.value)
    });
    let exceptions: Vec<String> = exceptions.collect();
    let program = event.tags.get("program");
    format!(
        "{program:?} {} {:?} {:?} {exceptions:?}",
        event.level, event.fingerprint, event.message
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(message: &str) -> Event<'static> {
        Event {
            message: Some(message.to_owned()),
            ..Event::new()
        }
    }

    #[test]
    fn a_thousand_times_is_one_report_and_a_count() {
        let mut flood = Flood::default();
        assert!(matches!(flood.judge(event("one"), true), Verdict::Send(_)));
        let mut kept = Vec::new();
        for _ in 0..999 {
            match flood.judge(event("one"), true) {
                Verdict::Keep(event) => kept.push(event),
                Verdict::Nothing => {}
                Verdict::Send(event) => assert_eq!(event.message.as_deref(), Some("never")),
            }
        }
        assert!(kept.len() < 20);
        assert!(
            kept.iter().all(|event| event.event_id == kept[0].event_id),
            "one over the other"
        );
        let last = flood.last();
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].tags["repeated"], "999");
        assert!(matches!(flood.judge(event("two"), true), Verdict::Send(_)));
    }

    #[test]
    fn the_last_report_of_a_run_says_that_there_were_more() {
        let mut flood = Flood::default();
        for number in 0..MOST_REPORTS {
            assert!(matches!(
                flood.judge(event(&number.to_string()), true),
                Verdict::Send(_)
            ));
        }
        let Verdict::Send(last) = flood.judge(event("more"), true) else {
            return assert_eq!("nothing sent", TOO_MANY);
        };
        assert_eq!(last.message.as_deref(), Some(TOO_MANY));
        for number in 0..50 {
            assert!(!matches!(
                flood.judge(event(&format!("more {number}")), true),
                Verdict::Send(_)
            ));
        }
        assert_eq!(flood.last()[0].tags["repeated"], "50");
    }

    #[test]
    fn two_starts_that_crashed_are_two_crashes() {
        let mut flood = Flood::default();
        for _ in 0..2 {
            assert!(matches!(flood.judge(event("one"), false), Verdict::Send(_)));
        }
    }
}
