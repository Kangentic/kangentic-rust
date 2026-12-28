//! How long each step of the start took, for a build of a developer (`startup-timer.ts`).

use std::sync::Mutex;

use kangentic_devtools::lag::host::{StartupTimeline, StartupTimelineSink};
use kangentic_devtools::lag::journal::StartupMark;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

use crate::lock;

/// `performance.now()`: milliseconds since some fixed moment.
pub type NowMs = Box<dyn Fn() -> f64 + Send + Sync>;

struct Mark {
    label: String,
    elapsed: f64,
}

#[derive(Default)]
struct State {
    marks: Vec<Mark>,
    /// The steps under way, and when each began.
    phases: Vec<(String, f64)>,
    sink: Option<StartupTimelineSink>,
}

/// Does nothing in a packaged app.
pub struct StartupTimer {
    is_packaged: bool,
    started_at: f64,
    now: NowMs,
    state: Mutex<State>,
}

impl StartupTimer {
    /// `initStartupTimer(startTime)`: the program began at `started_at` of the clock `now`.
    #[must_use]
    pub fn new(is_packaged: bool, started_at: f64, now: NowMs) -> Self {
        Self {
            is_packaged,
            started_at,
            now,
            state: Mutex::default(),
        }
    }

    /// `mark(label)`
    pub fn mark(&self, label: &str) {
        if self.is_packaged {
            return;
        }
        let now = (self.now)();
        let elapsed = now - self.started_at;
        lock(&self.state).marks.push(Mark {
            label: label.to_owned(),
            elapsed,
        });
    }

    /// `phase(label)`: a step begins.
    pub fn phase(&self, label: &str) {
        if self.is_packaged {
            return;
        }
        let now = (self.now)();
        let mut state = lock(&self.state);
        state.phases.retain(|(name, _)| name != label);
        state.phases.push((label.to_owned(), now));
    }

    /// `endPhase(label)`. A step that never began leaves no mark.
    pub fn end_phase(&self, label: &str) {
        if self.is_packaged {
            return;
        }
        let now = (self.now)();
        let mut state = lock(&self.state);
        let Some(place) = state.phases.iter().position(|(name, _)| name == label) else {
            return;
        };
        let (_, start) = state.phases.remove(place);
        let elapsed = now - self.started_at;
        state.marks.push(Mark {
            label: format!("{label} ({}ms)", js::to_fixed(now - start, 0)),
            elapsed,
        });
    }

    /// `finishStartupTimer()`: logs the marks, hands them on, and forgets them. The answer is what was logged.
    pub fn finish(&self) -> Option<String> {
        if self.is_packaged {
            return None;
        }
        let (marks, sink) = {
            let mut state = lock(&self.state);
            if state.marks.is_empty() {
                return None;
            }
            state.phases.clear();
            (std::mem::take(&mut state.marks), state.sink.clone())
        };
        let mut lines = vec![
            "\n[startup] Timeline:".to_owned(),
            format!("  {:<45} {:>8}", "Mark", "Elapsed"),
            format!("  {}", "-".repeat(55)),
        ];
        let marks: Vec<StartupMark> = marks
            .into_iter()
            .map(|mark| StartupMark {
                label: mark.label,
                elapsed_ms: Number::new(js::round(mark.elapsed)),
            })
            .collect();
        for mark in &marks {
            let elapsed = format!("{}ms", mark.elapsed_ms);
            lines.push(format!("  {:<45} {elapsed:>8}", mark.label));
        }
        let timeline = lines.join("\n") + "\n";
        tracing::info!("{timeline}");
        if let Some(sink) = sink {
            sink(&marks);
        }
        Some(timeline)
    }
}

impl StartupTimeline for StartupTimer {
    fn set_sink(&self, sink: Option<StartupTimelineSink>) {
        lock(&self.state).sink = sink;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};
    use std::sync::Arc;

    #[test]
    fn keeps_the_timeline_of_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "startup-timer") {
            let now = Arc::new(Mutex::new(0.0));
            let clock = now.clone();
            let mut steps = case.argument::<Vec<(f64, String, String)>>(1).into_iter();
            let (started_at, first, _) = steps.next().unwrap();
            assert_eq!(first, "init");
            let clock = Box::new(move || *clock.lock().unwrap());
            let timer = StartupTimer::new(case.argument(0), started_at, clock);
            let told = Arc::new(Mutex::new(Vec::<Value>::new()));
            let mut logged = Vec::new();
            for (time, action, label) in steps {
                *now.lock().unwrap() = time;
                match action.as_str() {
                    "mark" => timer.mark(&label),
                    "phase" => timer.phase(&label),
                    "end" => timer.end_phase(&label),
                    "listen" => {
                        let told = told.clone();
                        timer.set_sink(Some(Arc::new(move |marks| {
                            let marks: Vec<Value> = marks
                                .iter()
                                .map(|mark| json!({ "label": mark.label, "elapsedMs": mark.elapsed_ms }))
                                .collect();
                            told.lock().unwrap().push(json!(marks));
                        })));
                    }
                    "deaf" => timer.set_sink(None),
                    "finish" => logged.extend(timer.finish()),
                    other => panic!("the recording has a step {other}"),
                }
            }
            let told = told.lock().unwrap().clone();
            case.assert_returns(&json!({ "logged": logged, "told": told }));
        }
    }
}
