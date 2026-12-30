//! Scenes of the Command Terminal that the loops over all scenes cannot see into. Those compare cards, layers, form values and focus
//! after a cycle, but not how wide a tile is, and nothing there looks at the scenes that must not show the Earlier list.
//!
//! - The double-click on the seam arrives as a real one, and makes the pair even again that the drag made uneven. The cut then takes the
//!   pair away, so the widths are read while the cycle runs.
//! - Only the scene that sets the Earlier conversations has them, so the other figures keep a rail without a list.
use std::time::Duration;

use serde_json::Value;

use crate::expect::expect;
use crate::frame::Demo;
use crate::locator::Find;
use crate::runner::File;
use crate::scenes::{scene, text};
use crate::steps::set_timeout;

const EARLIER_ROW: &str = "[data-testid=\"command-terminal-earlier-row\"]";
const EARLIER_SEARCH: &str = "[data-testid=\"command-terminal-earlier-search\"]";

pub const FILE: File = File::free(&[
    (
        "command-terminal-tiled: the seam drag unevens the pair and its double-click evens it again",
        seam,
    ),
    (
        "the Earlier conversations seed > view=command-terminal as a still has no Earlier list in its rail",
        one_without_earlier,
    ),
    (
        "the Earlier conversations seed > view=command-terminal-tiled as a still has no Earlier list in its rail",
        tiled_without_earlier,
    ),
    (
        "the Earlier conversations seed > view=command-terminal-earlier as a still does show it (the selectors above can match)",
        with_earlier,
    ),
])
.lasting(Duration::from_secs(30));

/// Plays the scene eight times as fast, and keeps how far the two widths are apart while the first cycle runs. The next one opens an even
/// pair, which would otherwise pass for the double-click's. Folding the rail evens the pair by itself, so nothing counts after it.
const WATCH_WIDTHS: &str = r#"
window.__demoChoreographyRate = 8;
window.__tileWidthGaps = [];
{
  let isFolded = false;
  setInterval(() => {
    if ((document.documentElement.getAttribute('data-demo-cycles') ?? '0') !== '0') return;
    if (document.querySelector('[data-testid="command-terminal-rail"][data-collapsed="true"]')) isFolded = true;
    if (isFolded) return;
    const windows = document.querySelectorAll('[data-testid="command-terminal-panel"] [data-testid="command-terminal-window"]');
    if (windows.length !== 2) return;
    const [first, second] = [...windows].map((one) => one.getBoundingClientRect().width);
    window.__tileWidthGaps.push(Math.abs(first - second));
  }, 20);
}
"#;

fn seam() {
    set_timeout(90_000);
    let demo = Demo::open();
    demo.page.add_init_script(WATCH_WIDTHS);
    demo.goto_ready(&[
        ("view", "command-terminal-tiled"),
        ("embed", "1"),
        ("loop", "1"),
    ]);
    let root = demo.root();
    expect(&root)
        .timeout(60_000)
        .to_have_attribute("data-demo-cycles", "1");
    expect(&root)
        .not()
        .to_have_attribute("data-demo-choreography", "stopped");

    let gaps: Vec<f64> = demo.page.read("() => window.__tileWidthGaps", Value::Null);
    assert!(
        gaps.len() > 10,
        "the pair was looked at only {} times",
        gaps.len()
    );
    // The drag moves the seam by 40 pixels, so the widths are then about 80 apart.
    let uneven = gaps.iter().position(|gap| *gap > 20.0);
    let uneven = uneven.expect("the drag of the seam left the pair even");
    // The few pixels are rounding and a scrollbar, far less than the drag.
    assert!(
        gaps[uneven..].iter().any(|gap| *gap <= 4.0),
        "the double-click on the seam did not even the pair again"
    );
}

#[track_caller]
fn open_still(name: &str) -> Demo {
    let demo = Demo::open();
    demo.goto_ready(&[("view", name), ("embed", "1"), ("still", "1")]);
    let ready = text(&scene(name)["ready"]);
    expect(&demo.page.locator(ready).first()).to_be_visible();
    demo
}

#[track_caller]
fn has_no_earlier_list(name: &str) {
    let demo = open_still(name);
    expect(&demo.page.get_by_test_id("command-terminal-rail")).to_be_visible();
    expect(&demo.page.locator(EARLIER_ROW)).to_have_count(0);
    expect(&demo.page.locator(EARLIER_SEARCH)).to_have_count(0);
}

fn one_without_earlier() {
    has_no_earlier_list("command-terminal");
}

fn tiled_without_earlier() {
    has_no_earlier_list("command-terminal-tiled");
}

fn with_earlier() {
    let demo = open_still("command-terminal-earlier");
    expect(&demo.page.locator(EARLIER_SEARCH)).to_have_count(1);
    assert!(demo.page.locator(EARLIER_ROW).count() > 0);
}
