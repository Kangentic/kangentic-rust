//! A scene under `loop=1` plays its steps as a visitor would, comes back to where it began, and leaves at a visitor's first press.
use std::time::Duration;

use kangentic_browser_page::Media;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cycles::{
    BEGINS, RATE, ends_first_cycle, first_cycle, has_not_stopped, has_step, is_playing, moving,
    name, open_loop, plays_a_cycle, set_rate, steps,
};
use crate::expect::{expect, poll};
use crate::frame::{Demo, Wishes, expect_no_errors};
use crate::locator::{Find, Locator};
use crate::runner::{File, MadeCase};
use crate::scenes::text;
use crate::server::Gate;
use crate::steps::{pause, set_timeout};

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(60));

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![MadeCase::new(
        "the registry carries choreographies to play",
        has_some,
    )];
    for scene in moving() {
        let name = name(scene);
        cases.push(if plays_a_cycle(scene) {
            MadeCase::new(
                format!("view={name} under loop=1 plays a cycle back to rest with a clean console"),
                move || plays(scene),
            )
        } else {
            MadeCase::new(
                format!("view={name} under loop=1 holds its pose with a clean console"),
                move || holds(scene),
            )
        });
    }
    let visitors: [(&str, fn()); 5] = [
        (
            "a visitor's own click stops the choreography and takes the pointer away",
            stops_at_a_click,
        ),
        (
            "a visitor's click after the frame is ready but before the player has loaded stops the loop before it starts",
            stops_before_it_begins,
        ),
        (
            "a visitor's press mid-travel ends the step in flight: the choreography presses nothing after it",
            stops_on_its_way,
        ),
        (
            "a visitor who prefers reduced motion gets the rest, held, and no pointer",
            reduced_motion,
        ),
        (
            "a visitor's own click lets go of a held pose",
            lets_go_of_a_card,
        ),
    ];
    cases.extend(visitors.map(|(name, test)| MadeCase::new(name, test)));
    for (scene, held) in [
        ("card-drag", ".drag-overlay"),
        ("window-dock", "[data-testid=\"snap-preview\"]"),
    ] {
        for still in [false, true] {
            let how = if still {
                "as a still"
            } else {
                "live without loop=1"
            };
            cases.push(MadeCase::new(
                format!("view={scene} {how} lets go of its pose on a visitor's own click"),
                move || lets_go(scene, held, still),
            ));
        }
    }
    for (scene, holding) in [
        ("card-drag", true),
        ("window-dock", true),
        ("column-automation-edit", false),
    ] {
        let end = if holding {
            "ends a cycle with the pointer still drawn and goes straight to its drop"
        } else {
            "ends a cycle with the pointer gone and rests before the next"
        };
        cases.push(MadeCase::new(format!("view={scene} {end}"), move || {
            ends(scene, holding);
        }));
    }
    cases.push(MadeCase::new(
        "a still with a pose plays it without the choreography's pointer, and a still without one fetches no player",
        still_with_a_pose,
    ));
    cases
}

/// Without this an empty list would pass.
fn has_some() {
    assert!(moving().any(plays_a_cycle));
    assert!(moving().any(|scene| has_step(scene, "pose")));
}

fn cursor(demo: &Demo) -> Locator {
    demo.page.locator("[data-demo-cursor]")
}

/// The pose of such a scene is a card or a window in the hand. The last thing a cycle does is to carry it there again.
fn ends_with_a_held_drag(scene: &'static Value) -> bool {
    let steps = steps(scene);
    let pose = steps.iter().position(|step| step.get("pose").is_some());
    let last = pose.and_then(|place| place.checked_sub(1));
    last.is_some_and(|place| steps[place]["drag"]["hold"] == true)
}

/// Looks at an element at the moment the first cycle ends. A held thing is dropped right after that, and then it is hidden.
const LOOKS_AT_THE_END: &str = "(selector) => {
  new MutationObserver(() => {
    const root = document.documentElement;
    if (window.__isShownAtTheEnd !== undefined) return;
    if (root.getAttribute('data-demo-choreography') !== 'rest' || root.getAttribute('data-demo-cycles') !== '1') return;
    const element = document.querySelector(selector);
    const box = element?.getBoundingClientRect();
    window.__isShownAtTheEnd = !!box && box.width > 0 && box.height > 0 && getComputedStyle(element).visibility !== 'hidden';
  }).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-demo-choreography'] });
}";

fn plays(scene: &'static Value) {
    set_timeout(first_cycle(scene) + 30_000);
    let demo = Demo::open();
    let ready = text(&scene["ready"]);
    let drops_at_once = ends_with_a_held_drag(scene);
    if drops_at_once {
        demo.page
            .add_init_script(&format!("({LOOKS_AT_THE_END})({});", json!(ready)));
    }
    open_loop(&demo, name(scene));
    is_playing(&demo);
    ends_first_cycle(&demo, scene);
    // The player says here why it has stopped, so this comes first.
    expect_no_errors();
    has_not_stopped(&demo);
    if drops_at_once {
        let is_shown = demo.page.evaluate("() => window.__isShownAtTheEnd ?? null");
        assert_eq!(is_shown, true, "{ready} at the end of the cycle");
    } else {
        expect(&demo.page.locator(ready).first()).to_be_visible();
    }
    assert_eq!(demo.swept_nodes(), [""; 0]);
    expect_no_errors();
}

fn holds(scene: &'static Value) {
    set_timeout(first_cycle(scene) + 30_000);
    let demo = Demo::open();
    open_loop(&demo, name(scene));
    is_at_rest(&demo);
    expect(&cursor(&demo)).to_have_count(0);
    expect(&demo.page.locator(text(&scene["ready"])).first()).to_be_visible();
    assert_eq!(demo.swept_nodes(), [""; 0]);
    expect_no_errors();
}

#[track_caller]
fn is_at_rest(demo: &Demo) {
    expect(&demo.root())
        .timeout(BEGINS)
        .to_have_attribute("data-demo-choreography", "rest");
}

#[track_caller]
fn has_stopped(demo: &Demo) {
    expect(&demo.root()).to_have_attribute("data-demo-choreography", "stopped");
}

/// The scene of these cases. A press on the title of its dialog changes nothing in the form.
const DIALOG: &str = "column-automation-edit";

fn dialog_title(demo: &Demo) -> Locator {
    let dialog = demo.page.get_by_test_id("edit-automation-dialog");
    dialog.locator("h3").first()
}

/// Presses there without waiting for the title to stand still.
#[track_caller]
fn press_title(demo: &Demo) {
    let title = dialog_title(demo).bounding_box();
    demo.page.mouse_click(title.x + 8.0, title.y + 4.0);
}

fn stops_at_a_click() {
    let demo = Demo::open();
    open_loop(&demo, DIALOG);
    is_playing(&demo);
    expect(&cursor(&demo)).to_have_count(1);
    dialog_title(&demo).click();
    has_stopped(&demo);
    expect(&cursor(&demo)).to_have_count(0);
    expect(&demo.page.locator("[data-demo-hover]")).to_have_count(0);
    let cycles = demo.root().get_attribute("data-demo-cycles");
    // A whole cycle takes less than this.
    pause(4_000);
    let cycles = cycles.unwrap_or_else(|| "0".to_owned());
    expect(&demo.root()).to_have_attribute("data-demo-cycles", cycles.as_str());
    expect_no_errors();
}

/// The player comes after the frame is ready. The server holds it back, so that the press falls into the time before it.
fn stops_before_it_begins() {
    let demo = Demo::open();
    let asked = demo.requests();
    let gate = Gate::default();
    let held = gate.clone();
    demo.server.answer(move |path| {
        if path.contains("/assets/choreography-") {
            held.wait();
        }
        None
    });
    open_loop(&demo, DIALOG);
    // Without both of these the press would meet a player that listens already.
    poll(|| asked.containing("/assets/choreography-").len()).until(|count| *count > 0);
    let has_no_player = || {
        expect(&demo.root())
            .not()
            .to_have_some_attribute("data-demo-choreography");
    };
    has_no_player();
    press_title(&demo);
    has_no_player();
    gate.open();
    let never_plays = || {
        has_stopped(&demo);
        expect(&demo.root()).to_have_attribute("data-demo-cycles", "0");
        expect(&cursor(&demo)).to_have_count(0);
    };
    never_plays();
    // The first rest is a third of a second here.
    pause(3_000);
    never_plays();
    expect_no_errors();
}

/// The pointer is slow here, so it is on its way to its first aim when the visitor presses. That step must not press there any more.
fn stops_on_its_way() {
    let demo = Demo::open();
    set_rate(&demo, 0.25);
    demo.page.add_init_script(
        "window.__presses = [];
         for (const type of ['pointerdown', 'mousedown']) {
           window.addEventListener(type, (event) => window.__presses.push([type, event.isTrusted]), { capture: true });
         }",
    );
    demo.goto_ready(&[("view", DIALOG), ("embed", "1"), ("loop", "1")]);
    expect(&demo.root())
        .timeout(30_000)
        .to_have_attribute("data-demo-choreography", "playing");
    press_title(&demo);
    has_stopped(&demo);
    // Time for the press, and for the 360 ms that it is held at this rate.
    pause(1_500);
    let presses: Vec<(String, bool)> = demo.page.read("() => window.__presses", Value::Null);
    let own = ("pointerdown".to_owned(), true);
    let visitor = presses.iter().position(|press| *press == own);
    let after = &presses[visitor.expect("the visitor's press")..];
    assert!(after.iter().all(|(_, is_visitor)| *is_visitor), "{after:?}");
    expect_no_errors();
}

fn reduced_motion() {
    let demo = Demo::open();
    demo.page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    open_loop(&demo, DIALOG);
    is_at_rest(&demo);
    // A cycle would have begun by then.
    pause(3_000);
    expect(&demo.root()).to_have_attribute("data-demo-choreography", "rest");
    expect(&demo.root()).to_have_attribute("data-demo-cycles", "0");
    expect(&cursor(&demo)).to_have_count(0);
    expect_no_errors();
}

fn lets_go_of_a_card() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "card-drag"), ("embed", "1"), ("loop", "1")]);
    is_at_rest(&demo);
    let card = demo.page.locator(".drag-overlay");
    expect(&card).to_be_visible();
    // Below the cards of a lane, where a press does nothing.
    let lane = demo.page.locator("[data-swimlane-name=\"To Do\"]");
    let lane = lane.bounding_box();
    demo.page
        .mouse_click(lane.x + lane.width / 2.0, lane.y + lane.height - 24.0);
    has_stopped(&demo);
    expect(&card).to_have_count(0);
    expect_no_errors();
}

/// The site's dialog has no loop, and some visitors get a still. Without this a card would stay in the air there.
fn lets_go(scene: &str, held: &str, still: bool) {
    let demo = Demo::open();
    let wishes: Wishes = &[("view", scene), ("embed", "1"), ("still", "1")];
    demo.goto_ready(if still { wishes } else { &wishes[..2] });
    let held = demo.page.locator(held);
    expect(&held).to_be_visible();
    // The name of the app in the title bar.
    demo.page.mouse_click(60.0, 20.0);
    has_stopped(&demo);
    expect(&held).to_be_hidden();
    expect(&demo.page.locator("[data-demo-hover]")).to_have_count(0);
    expect_no_errors();
}

const NOTES_EACH_STATE: &str = "window.__states = [];
new MutationObserver((records) => {
  for (const _ of records) {
    const root = document.documentElement;
    window.__states.push({
      state: root.getAttribute('data-demo-choreography') ?? '',
      cycles: root.getAttribute('data-demo-cycles') ?? '',
      cursor: document.querySelector('[data-demo-cursor]')?.style.opacity ?? 'none',
      holds: document.querySelector('.drag-overlay, [data-testid=\"snap-preview\"]:not([style*=\"display: none\"])') !== null,
      at: performance.now(),
    });
  }
}).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-demo-choreography'] });";

#[derive(Debug, Deserialize)]
struct State {
    state: String,
    cycles: String,
    /// How the pointer is drawn: `1`, `0`, or `none`.
    cursor: String,
    holds: bool,
    at: f64,
}

/// A hand that holds something stays, and drops it a moment later. At rest there is no pointer, and a long pause.
fn ends(scene: &str, holding: bool) {
    set_timeout(90_000);
    let demo = Demo::open();
    demo.page.add_init_script(NOTES_EACH_STATE);
    open_loop(&demo, scene);
    let end_and_next = |states: &[State]| {
        let end = states
            .iter()
            .position(|state| state.state == "rest" && state.cycles == "1")?;
        let next = states[end..]
            .iter()
            .position(|state| state.state == "playing")?;
        Some((end, end + next))
    };
    let states = poll(|| -> Vec<State> { demo.page.read("() => window.__states", Value::Null) })
        .timeout(60_000)
        .until(|states| end_and_next(states).is_some());
    let (end, next) = end_and_next(&states).expect("the end of a cycle and the next one");
    let between = states[next].at - states[end].at;
    let rest = 3_500.0 / f64::from(RATE);
    let end = &states[end];
    if holding {
        assert_eq!(end.cursor, "1", "the hand is gone");
        assert!(end.holds, "it holds nothing");
        assert!(between < rest / 2.0, "it rested for {between} ms");
    } else {
        assert_eq!(end.cursor, "0", "the pointer is still there");
        assert!(between > rest * 0.8, "it rested for only {between} ms");
    }
    has_not_stopped(&demo);
    expect_no_errors();
}

fn still_with_a_pose() {
    let demo = Demo::open();
    let asked = demo.requests();
    let players = || asked.containing("/choreography-").len();
    demo.goto_ready(&[("view", "card-drag"), ("embed", "1"), ("still", "1")]);
    expect(&demo.page.locator(".drag-overlay")).to_be_visible();
    expect(&cursor(&demo)).to_have_count(0);
    expect(&demo.root())
        .not()
        .to_have_some_attribute("data-demo-choreography");
    assert_eq!(players(), 1);
    demo.goto_ready(&[("view", DIALOG), ("embed", "1"), ("still", "1")]);
    assert_eq!(players(), 1, "a still without a pose loads a player");
}
