//! The line comparisons against recordings of monaco's own.

use kangentic_diff_editor::compare::{
    Algorithm, CompareOptions, Pace, compare_lines, compare_texts, normalized,
};
use kangentic_diff_editor::ranges::{LinesDiff, Range};
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::load;
use serde_json::{Value, json};
use std::cell::Cell;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// Moves on by one millisecond at each look, and never rests.
#[derive(Default)]
struct Ticking(Cell<f64>);

impl Pace for Ticking {
    fn now(&self) -> f64 {
        let now = self.0.get();
        self.0.set(now + 1.0);
        now
    }

    async fn breathe(&self) {}
}

/// Everything a comparison waits for is ready at once here, so the first look has the answer.
fn finish<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    loop {
        if let Poll::Ready(value) = work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return value;
        }
    }
}

fn plain(diff: &LinesDiff) -> Value {
    let numbers = |range: &Range| {
        [
            range.start.line,
            range.start.column,
            range.end.line,
            range.end.column,
        ]
    };
    let changes = diff.changes.iter().map(|change| {
        let inner = change.inner.as_ref().map(|inner| {
            inner
                .iter()
                .map(|change| [numbers(&change.original), numbers(&change.modified)].concat())
                .collect::<Vec<_>>()
        });
        json!([
            change.original.start,
            change.original.end,
            change.modified.start,
            change.modified.end,
            inner
        ])
    });
    json!({ "hitTimeout": diff.hit_timeout, "changes": changes.collect::<Vec<_>>() })
}

#[test]
fn looks_at_no_line_beside_an_empty_text() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "compare-texts") {
        let text = |index: usize| Text::new(&case.argument::<String>(index));
        let options = CompareOptions {
            algorithm: Algorithm::Advanced,
            ignore_trim_whitespace: false,
            max_computation_time: 0.0,
        };
        let diff = finish(compare_texts(
            &text(0),
            &text(1),
            options,
            &Ticking::default(),
        ));
        case.assert_returns(&plain(&diff));
    }
}

/// The recording of the hidden lines has what this step answers.
#[test]
fn a_change_of_whole_lines_ends_where_the_next_line_starts() {
    let [original, modified] = ["a\nb\nc", "x\ny\nc"].map(Text::new);
    let options = CompareOptions {
        algorithm: Algorithm::Advanced,
        ignore_trim_whitespace: false,
        max_computation_time: 0.0,
    };
    let pace = Ticking::default();
    let lines = finish(compare_lines(
        original.lines(),
        modified.lines(),
        options,
        &pace,
    ))
    .changes;
    let texts = finish(compare_texts(&original, &modified, options, &pace)).changes;
    assert_ne!(texts, lines);
    assert_eq!(texts, normalized(lines, &original, &modified));
}

#[test]
fn both_comparisons_answer_as_monaco_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "compare-lines") {
        let algorithm = if case.argument::<String>(0) == "advanced" {
            Algorithm::Advanced
        } else {
            Algorithm::Legacy
        };
        let lines = |index: usize| {
            case.argument::<String>(index)
                .split('\n')
                .map(|line| line.encode_utf16().collect())
                .collect::<Vec<Vec<u16>>>()
        };
        let options = CompareOptions {
            algorithm,
            ignore_trim_whitespace: case.argument(3),
            max_computation_time: case.argument(4),
        };
        let diff = finish(compare_lines(
            &lines(1),
            &lines(2),
            options,
            &Ticking::default(),
        ));
        case.assert_returns(&plain(&diff));
    }
}
