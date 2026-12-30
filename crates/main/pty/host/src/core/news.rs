//! What the output buffers tell the core. The core works it off right after each call of theirs, so none of it
//! runs while the buffers are borrowed.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::error::Error;
use std::rc::Rc;
use std::time::Instant;

use kangentic_pty_output::buffer::manager::{
    OutputListener, OutputTrace, SampleSource, SettleReason,
};
use serde_json::{Map, Value, json};

/// One piece of news, about a session.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum News {
    /// `onFlush`
    Flushed {
        text: String,
        end_offset: usize,
    },
    /// `onDrain`: a scrollback answer took this text with it.
    Drained {
        text: String,
        end_offset: usize,
    },
    AltScreen(bool),
    BracketedPaste(bool),
    /// `onPendingChange`, in UTF-16 units.
    Pending(usize),
    Trace(OutputTrace),
    /// A flush that was to wait this many milliseconds ran.
    FlushTimer {
        planned_ms: i64,
        armed_at: Instant,
    },
}

/// The sessions somebody reads the output of.
#[derive(Debug, Default)]
pub(super) struct Attention {
    /// Those a window shows.
    pub focused: RefCell<HashSet<String>>,
    /// Those a window shows that gets them through a port, as the windows of a remote host do.
    pub sent_to_ports: RefCell<HashSet<String>>,
    /// Those the app reads.
    pub tapped: RefCell<HashSet<String>>,
}

impl Attention {
    pub(super) fn is_focused(&self, session_id: &str) -> bool {
        self.focused.borrow().contains(session_id)
    }

    pub(super) fn is_tapped(&self, session_id: &str) -> bool {
        self.tapped.borrow().contains(session_id)
    }
}

pub(super) type NewsQueue = Rc<RefCell<VecDeque<(String, News)>>>;

/// Keeps the news of the buffers until the core works it off.
#[derive(Debug)]
pub(super) struct NewsKeeper {
    pub news: NewsQueue,
    pub attention: Rc<Attention>,
    pub is_development: bool,
}

impl NewsKeeper {
    fn keep(&self, session_id: &str, news: News) {
        self.news
            .borrow_mut()
            .push_back((session_id.to_owned(), news));
    }
}

impl OutputListener for NewsKeeper {
    fn flushed(&mut self, session_id: &str, text: &str, end_offset: usize) {
        let text = text.to_owned();
        self.keep(session_id, News::Flushed { text, end_offset });
    }

    fn drained(
        &mut self,
        session_id: &str,
        text: &str,
        end_offset: usize,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let text = text.to_owned();
        self.keep(session_id, News::Drained { text, end_offset });
        Ok(())
    }

    /// Never called, because [`Self::drained`] cannot fail. So `drain_listener` is never reported.
    fn drain_failed(&mut self, _error: &(dyn Error + Send + Sync)) {}

    fn alt_screen_entered(&mut self, session_id: &str) {
        self.keep(session_id, News::AltScreen(true));
    }

    fn alt_screen_left(&mut self, session_id: &str) {
        self.keep(session_id, News::AltScreen(false));
    }

    fn bracketed_paste_changed(&mut self, session_id: &str, is_on: bool) {
        self.keep(session_id, News::BracketedPaste(is_on));
    }

    /// Whether a flush is cut into slices. In the original each session that a window shows is, which lets no more
    /// than 16 MB a second through. A window that joined the terminal does not read the flushes, and holds the
    /// program up by itself while it is behind.
    fn has_flush_consumer(&self, session_id: &str) -> bool {
        self.attention.sent_to_ports.borrow().contains(session_id)
            || self.attention.is_tapped(session_id)
    }

    fn pending_changed(&mut self, session_id: &str, units: usize) {
        self.keep(session_id, News::Pending(units));
    }

    fn trace(&mut self, session_id: &str, event: OutputTrace) {
        if self.is_development {
            self.keep(session_id, News::Trace(event));
        }
    }

    fn flush_probe(&self) -> Option<Instant> {
        self.is_development.then(Instant::now)
    }

    fn flush_timer_ran(&mut self, session_id: &str, planned_ms: i64, armed_at: Instant) {
        self.keep(
            session_id,
            News::FlushTimer {
                planned_ms,
                armed_at,
            },
        );
    }
}

/// The name and the details a step has in the terminal trace.
pub(super) fn trace_entry(event: OutputTrace) -> (&'static str, Map<String, Value>) {
    let (name, detail) = match event {
        OutputTrace::Resize { from, to } => (
            "pty-resize",
            json!({ "fromCols": from.0, "toCols": to.0, "fromRows": from.1, "toRows": to.1 }),
        ),
        OutputTrace::Settle { reason, detail } => {
            let mut members = json!({ "reason": reason.as_str() });
            if let Some(detail) = detail {
                let (elapsed, columns, rows) = match reason {
                    SettleReason::StaleStamp => ("ageMs", "lastCols", "lastRows"),
                    SettleReason::Marker
                    | SettleReason::MarkerAndQuiesce
                    | SettleReason::MarkerlessQuiesce
                    | SettleReason::Deadline => {
                        ("waitedMs", "lastColsAtSample", "lastRowsAtSample")
                    }
                    _ => ("waitedMs", "lastCols", "lastRows"),
                };
                members[elapsed] = detail.elapsed_ms.into();
                members[columns] = detail.columns.into();
                members[rows] = detail.rows.into();
                if columns == "lastColsAtSample" {
                    members["stacked"] = detail.is_stacked.into();
                }
            }
            ("settle", members)
        }
        OutputTrace::ReplayDrain { units } => ("replay-drain", json!({ "bytes": units })),
        OutputTrace::ScrollbackSample { source, units } => {
            let route = match source {
                SampleSource::ByteReplay => None,
                SampleSource::AltScreen => Some("alt-screen"),
                SampleSource::GeometryChange => Some("geometry-change"),
            };
            let detail = route.map_or_else(
                || json!({ "source": "byte-replay", "bytes": units }),
                |route| json!({ "source": "parsed-grid", "route": route, "bytes": units, "tailBytes": 0 }),
            );
            ("scrollback-sample", detail)
        }
    };
    match detail {
        Value::Object(members) => (name, members),
        _ => (name, Map::new()),
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::Instant;

    use kangentic_pty_output::buffer::manager::{
        OutputListener, OutputTrace, SampleSource, SettleDetail, SettleReason,
    };
    use serde_json::{Value, json};

    use super::{News, NewsKeeper, NewsQueue, trace_entry};

    fn settle(reason: SettleReason, has_detail: bool) -> OutputTrace {
        let detail = has_detail.then_some(SettleDetail {
            elapsed_ms: 40,
            columns: 100,
            rows: 30,
            is_stacked: true,
        });
        OutputTrace::Settle { reason, detail }
    }

    /// The names and the members are those `pty-buffer-manager.ts` gives `traceTerminal`.
    #[test]
    fn a_development_build_shows_each_step_under_the_names_of_the_original() {
        let check = |step: OutputTrace, name: &str, detail: Value| {
            let (found, members) = trace_entry(step);
            assert_eq!((found, Value::Object(members)), (name, detail), "{step:?}");
        };
        let resize = OutputTrace::Resize {
            from: (80, 24),
            to: (100, 30),
        };
        check(
            resize,
            "pty-resize",
            json!({ "fromCols": 80, "toCols": 100, "fromRows": 24, "toRows": 30 }),
        );
        for (reason, name) in [
            (SettleReason::NotArmed, "not-armed"),
            (SettleReason::Joined, "joined"),
        ] {
            check(settle(reason, false), "settle", json!({ "reason": name }));
        }
        check(
            settle(SettleReason::StaleStamp, true),
            "settle",
            json!({ "reason": "stale-stamp", "ageMs": 40, "lastCols": 100, "lastRows": 30 }),
        );
        for (reason, name) in [
            (SettleReason::NoTuiMarker, "no-tui-marker"),
            (SettleReason::NoMarkerFirstFrame, "no-marker-first-frame"),
            (SettleReason::NoMarkerQuiesce, "no-marker-quiesce"),
            (SettleReason::NoMarkerDeadline, "no-marker-deadline"),
        ] {
            check(
                settle(reason, true),
                "settle",
                json!({ "reason": name, "waitedMs": 40, "lastCols": 100, "lastRows": 30 }),
            );
        }
        for (reason, name) in [
            (SettleReason::Marker, "marker"),
            (SettleReason::MarkerAndQuiesce, "marker-and-quiesce"),
            (SettleReason::MarkerlessQuiesce, "markerless-quiesce"),
            (SettleReason::Deadline, "deadline"),
        ] {
            check(
                settle(reason, true),
                "settle",
                json!({
                    "reason": name, "waitedMs": 40, "lastColsAtSample": 100,
                    "lastRowsAtSample": 30, "stacked": true,
                }),
            );
        }
        check(
            OutputTrace::ReplayDrain { units: 7 },
            "replay-drain",
            json!({ "bytes": 7 }),
        );
        let sample = |source| OutputTrace::ScrollbackSample { source, units: 7 };
        check(
            sample(SampleSource::ByteReplay),
            "scrollback-sample",
            json!({ "source": "byte-replay", "bytes": 7 }),
        );
        for (source, route) in [
            (SampleSource::AltScreen, "alt-screen"),
            (SampleSource::GeometryChange, "geometry-change"),
        ] {
            check(
                sample(source),
                "scrollback-sample",
                json!({ "source": "parsed-grid", "route": route, "bytes": 7, "tailBytes": 0 }),
            );
        }
    }

    #[test]
    fn only_a_development_build_keeps_the_steps_and_times_its_flushes() {
        for is_development in [false, true] {
            let news = NewsQueue::default();
            let mut keeper = NewsKeeper {
                news: Rc::clone(&news),
                attention: Rc::default(),
                is_development,
            };
            let step = OutputTrace::ReplayDrain { units: 1 };
            keeper.trace("session-1", step);
            assert_eq!(keeper.flush_probe().is_some(), is_development);
            let kept: Vec<_> = news.borrow_mut().drain(..).collect();
            let expected: Vec<(String, News)> = if is_development {
                vec![("session-1".to_owned(), News::Trace(step))]
            } else {
                Vec::new()
            };
            assert_eq!(kept, expected);
            // Who armed the timer asked for a probe, so what it says is kept in either build.
            let armed_at = Instant::now();
            keeper.flush_timer_ran("session-1", 16, armed_at);
            let timer = News::FlushTimer {
                planned_ms: 16,
                armed_at,
            };
            let kept = news.borrow_mut().pop_front();
            assert_eq!(kept, Some(("session-1".to_owned(), timer)));
        }
    }
}
