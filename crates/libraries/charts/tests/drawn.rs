//! Every chart of the example, drawn with no page, beside what `tests/page/drawn.spec.ts` recorded of Recharts.

use std::rc::Rc;

use kangentic_charts::pointing::Pointing;
use kangentic_charts::stage::Format;
use serde_json::Value;

use super::cases::{self, Kind};
use super::markup::{answers, difference, draw, lines_of, text_size};

/// `digest` of `tests/page/page.ts`: the sum of a list that is too long to keep.
fn sum(lines: &[String]) -> u32 {
    let text = lines.join("\n");
    text.chars().fold(0, |sum: u32, letter| {
        sum.wrapping_mul(31).wrapping_add(u32::from(letter))
    })
}

#[test]
fn every_chart_has_the_elements_of_recharts() {
    let recorded = answers("drawn.json");
    let text_size = text_size();
    let mut compared = 0;
    let mut wrong = Vec::new();
    for case in cases::all().iter().cloned().map(Rc::new) {
        let known = &recorded[&format!("{}: every element", case.name)];
        // A ring starts elsewhere when it has changed. The page test looks at that.
        let states = if case.chart == Kind::Ring {
            1
        } else {
            case.states.len()
        };
        for state in 0..states {
            let ours = draw(&case, state, Pointing::default(), None, &text_size);
            let theirs = &known[&format!("values {state}")];
            let found = if let Value::Object(digest) = theirs {
                difference(&ours[..40], &lines_of(&digest["first"])).or_else(|| {
                    let theirs = (digest["count"].as_u64(), digest["sum"].as_u64());
                    let ours = (Some(ours.len() as u64), Some(u64::from(sum(&ours))));
                    (ours != theirs).then(|| format!("{ours:?}, and Recharts has {theirs:?}"))
                })
            } else {
                difference(&ours, &lines_of(theirs))
            };
            compared += 1;
            wrong.extend(found.map(|found| format!("{} {state}, {found}", case.name)));
        }
    }
    assert!(compared >= 46, "only {compared} were compared");
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
}

/// A chart is drawn again for a property that is another one, so a format that is only cloned has to stay the same.
#[test]
fn a_format_is_the_same_only_as_its_clone() {
    let format = Format::new(|value| format!("{value} tokens"));
    let clone = format.clone();
    let other = Format::new(|value| format!("{value} tokens"));
    assert_eq!(clone.write(2.0), "2 tokens");
    assert!(format == clone);
    assert!(format != other);
}
