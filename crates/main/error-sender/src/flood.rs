//! Holds back what came before in this run. One failure a thousand times is one report, and one more that has the count.

use std::collections::HashMap;

use kangentic_crash_reports::Repeats;
use sentry::protocol::{Event, Frame, Level};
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
    fn new(first: &Event<'static>, repeats: Repeats) -> Self {
        let mut first = Box::new(first.clone());
        first.event_id = Uuid::new_v4();
        Self { first, repeats }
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
            self.seen
                .insert(key, Again::new(&event, Repeats::default()));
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
        // This one was not sent, so it counts already.
        self.rest = Some(Again::new(&last, Repeats::after_one()));
        Verdict::Send(Box::new(last))
    }

    /// The counts at the end of the run that are not written yet.
    pub fn last(&mut self) -> Vec<Event<'static>> {
        let all = self.seen.values_mut().chain(&mut self.rest);
        all.filter_map(|again| again.repeats.last().map(|count| *again.with(count)))
            .collect()
    }
}

/// What makes two reports the same: who, how bad, which words and which place. A page that crashed and one without memory
/// have the same words, and differ in the reason.
fn key(event: &Event<'static>) -> String {
    let exceptions = event.exception.values.iter().map(|exception| {
        let frames = exception.stacktrace.iter().flat_map(|stack| &stack.frames);
        let place = frames.last().map(|frame| {
            let code = place_in_file(frame);
            (&frame.filename, frame.lineno, &frame.function, code)
        });
        format!("{} {:?} {place:?}", exception.ty, exception.value)
    });
    let exceptions: Vec<String> = exceptions.collect();
    let who = ["program", "exit.reason"].map(|name| event.tags.get(name));
    format!(
        "{who:?} {} {:?} {:?} {exceptions:?}",
        event.level, event.fingerprint, event.message
    )
}

/// The program or the page a frame is in, and how far into it. Each process has a program at another place in memory, so its
/// address alone says nothing. WebKit names only the function.
fn place_in_file(frame: &Frame) -> Option<(Option<&str>, u64)> {
    let start = match frame.image_addr {
        Some(start) => start.0,
        None if frame.addr_mode.is_some() => 0,
        None => return None,
    };
    let address = frame.instruction_addr?.0;
    Some((frame.package.as_deref(), address.wrapping_sub(start)))
}

#[cfg(test)]
mod tests {
    use sentry::protocol::{Addr, Exception, Stacktrace};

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
        assert_eq!(flood.last()[0].tags["repeated"], "51");
    }

    /// `None` for the start of a program: the page has none.
    fn thrown(
        package: &str,
        function: Option<&str>,
        start: Option<u64>,
        at: u64,
    ) -> Event<'static> {
        let frame = Frame {
            package: Some(package.to_owned()),
            function: function.map(str::to_owned),
            addr_mode: start.is_none().then(|| "rel:0".to_owned()),
            image_addr: start.map(Addr),
            instruction_addr: Some(Addr(at)),
            ..Frame::default()
        };
        let thrown = Exception {
            ty: "Panic".to_owned(),
            stacktrace: Some(Stacktrace {
                frames: vec![Frame::default(), frame],
                ..Stacktrace::default()
            }),
            ..Exception::default()
        };
        Event {
            exception: vec![thrown].into(),
            ..Event::new()
        }
    }

    #[test]
    fn a_place_in_a_program_is_the_same_wherever_the_program_lies() {
        let one = key(&thrown("app.exe", None, Some(0x1000), 0x1234));
        assert_eq!(one, key(&thrown("app.exe", None, Some(0x9000), 0x9234)));
        for other in [
            thrown("app.exe", None, Some(0x1000), 0x1235),
            thrown("library.dll", None, Some(0x1000), 0x1234),
            // Only the page counts from the start of its file.
            thrown("app.exe", None, None, 0x9234),
        ] {
            assert_ne!(one, key(&other));
        }
        let unknown = |at| {
            let mut event = thrown("nowhere", None, None, at);
            let error = &mut event.exception.values[0];
            error.stacktrace.as_mut().unwrap().frames[1].addr_mode = None;
            event
        };
        assert_eq!(key(&unknown(1)), key(&unknown(2)));
    }

    #[test]
    fn two_reports_differ_in_who_how_bad_and_where() {
        let one = thrown("page.wasm", Some("wasm-function[7]"), None, 7);
        let changed = |change: fn(&mut Event<'static>)| {
            let mut event = one.clone();
            change(&mut event);
            event
        };
        assert_eq!(
            key(&one),
            key(&changed(|event| event.event_id = Uuid::nil()))
        );
        for other in [
            thrown("page.wasm", Some("wasm-function[8]"), None, 7),
            thrown("page.wasm", Some("wasm-function[7]"), None, 8),
            changed(|event| event.level = Level::Fatal),
            changed(|event| event.fingerprint = vec!["group".into()].into()),
            changed(|event| event.message = Some("words".to_owned())),
            changed(|event| event.exception.values[0].ty = "TypeError".to_owned()),
            changed(|event| event.exception.values[0].value = Some("words".to_owned())),
            changed(|event| {
                event.tags.insert("program".to_owned(), "core".to_owned());
            }),
        ] {
            assert_ne!(key(&one), key(&other));
        }
    }

    #[test]
    fn two_starts_that_crashed_are_two_crashes() {
        let mut flood = Flood::default();
        for _ in 0..2 {
            assert!(matches!(flood.judge(event("one"), false), Verdict::Send(_)));
        }
    }
}
