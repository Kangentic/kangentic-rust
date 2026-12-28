//! Holds the line comparisons against monaco's on real file changes. `scripts/port-trials/diff-history.mjs` writes them.

use kangentic_diff_editor::compare::{Algorithm, CompareOptions, Pace, compare_lines};
use kangentic_diff_editor::ranges::Range;
use serde_json::{Value, json};
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

struct Clock(Instant);

impl Pace for Clock {
    fn now(&self) -> f64 {
        self.0.elapsed().as_secs_f64() * 1000.0
    }

    async fn breathe(&self) {}
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("name the file diff-history.mjs wrote")?;
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let numbers = |range: &Range| {
        [
            range.start.line,
            range.start.column,
            range.end.line,
            range.end.column,
        ]
    };
    let (mut different, mut spent, mut longest) = (0, 0.0_f64, 0.0_f64);
    for case in &cases {
        // The model of monaco takes these three for the end of a line.
        let lines = |name: &str| -> Vec<Vec<u16>> {
            let text = case[name]
                .as_str()
                .unwrap_or_default()
                .replace("\r\n", "\n");
            text.split(['\r', '\n'])
                .map(|line| line.encode_utf16().collect())
                .collect()
        };
        let (original, modified) = (lines("original"), lines("modified"));
        let options = CompareOptions {
            algorithm: if case["algorithm"] == "advanced" {
                Algorithm::Advanced
            } else {
                Algorithm::Legacy
            },
            ignore_trim_whitespace: case["ignoreTrimWhitespace"] == true,
            max_computation_time: 0.0,
        };
        let clock = Clock(Instant::now());
        let work = pin!(compare_lines(&original, &modified, options, &clock));
        let Poll::Ready(diff) = work.poll(&mut Context::from_waker(Waker::noop())) else {
            return Err("nothing here waits".into());
        };
        let took = clock.now();
        spent += took;
        longest = longest.max(took);
        let changes: Vec<Value> = diff
            .changes
            .iter()
            .map(|change| {
                let inner = change.inner.as_ref().map(|inner| {
                    inner
                        .iter()
                        .map(|change| {
                            [numbers(&change.original), numbers(&change.modified)].concat()
                        })
                        .collect::<Vec<_>>()
                });
                json!([
                    change.original.start,
                    change.original.end,
                    change.modified.start,
                    change.modified.end,
                    inner
                ])
            })
            .collect();
        if json!(changes) != case["changes"] {
            different += 1;
            println!(
                "different: {} {} {}",
                case["file"], case["algorithm"], case["ignoreTrimWhitespace"]
            );
        }
    }
    println!(
        "{different} of {} come out different. {spent:.0} ms in all, {longest:.0} ms at most",
        cases.len()
    );
    Ok(())
}
