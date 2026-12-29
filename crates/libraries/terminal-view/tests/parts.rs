//! Short random programs, each about one part of the terminal, against what the original did. `fixtures/parts.ts`
//! makes them from a seed. A case that differs is named by its part and seed.

use kangentic_port_fixtures::{Case, load};
use serde_json::Value;

use super::view::{SYSTEMS, compare, run};

fn compare_part(part: &str) {
    for (system, platform) in SYSTEMS {
        let cases = load(env!("CARGO_MANIFEST_DIR"), &format!("view-parts-{system}"));
        let cases: Vec<Case> = cases
            .into_iter()
            .filter(|case| case.argument::<String>(0) == part)
            .collect();
        assert!(!cases.is_empty(), "no case of {part}");
        compare(&cases, |case| {
            let acts: Vec<Value> = case.argument(4);
            run(case.argument(2), case.argument(3), platform, &acts)
        });
    }
}

/// What is copied is what the user saw marked.
#[test]
fn selects_the_same_in_random_programs() {
    compare_part("select");
}

/// The find bar counts and marks the same matches.
#[test]
fn finds_the_same_in_random_programs() {
    compare_part("search");
}

/// A click opens what is under the mouse, and nothing else.
#[test]
fn opens_the_same_links_in_random_programs() {
    compare_part("links");
}

/// The wheel, the bar, fingers and the page all end on the same line.
#[test]
fn scrolls_the_same_in_random_programs() {
    compare_part("scroll");
}

/// A program gets what the user typed or pasted, once.
#[test]
fn types_the_same_in_random_programs() {
    compare_part("keys");
}

/// A program that reads the mouse gets every press in the form it asked for.
#[test]
fn reports_the_same_mouse_in_random_programs() {
    compare_part("mouse");
}
