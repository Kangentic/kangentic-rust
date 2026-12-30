//! The marks that say what an agent does. They come from a library with a style of its own, and what goes wrong with it is quiet: a mark
//! that is drawn and never moves, moves in a way that stops when the page is busy, starts anew beside the others, or has the size of
//! the library. Which mark each state has is looked at here only for a card that waits.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use crate::app::{fill, load_app, mock_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::values::matches;

pub const FILE: File = File::free(&[
    (
        "Activity marks > the packaged activity.css reaches the cascade and drives a COMPOSITED rotation",
        motion,
    ),
    (
        "Activity marks > every mark on screen is anchored to the document timeline, so none can restart",
        in_step,
    ),
    (
        "Activity marks > a mark REBUILT after mount (idle -> working mid-session) re-anchors instead of keeping its own creation-time phase",
        rebuilt_mark,
    ),
    (
        "Activity marks > marks render at their call site size, not the packaged 24px",
        sizes,
    ),
    (
        "Activity marks > a static mark carries no motion group at all",
        static_mark,
    ),
    (
        "Activity marks > the card draws agent-idle for a finished turn, static, amber, at 16px, named by its wait",
        finished_turn,
    ),
    (
        "Activity marks > the card draws agent-stopped for a stopped card, static, amber, at 16px, named by its wait",
        stopped_card,
    ),
    (
        "Activity marks > the card draws agent-question for a question, static, amber, at 16px, named by its wait",
        question,
    ),
    (
        "Activity marks > the card draws agent-approval for an approval, static, amber, at 16px, named by its wait",
        approval,
    ),
    (
        "Activity marks > the card draws agent-question for a wait of unknown kind, static, amber, at 16px, named by its wait",
        unknown_wait,
    ),
    (
        "Activity marks > a stopped card takes the pennant in place, with no tip, when the board says so after the idle",
        stopped_later,
    ),
    (
        "Activity marks > a wait that turns from a question into an approval swaps the mark in place",
        question_to_approval,
    ),
    (
        "Activity marks > a waiting card keeps its elapsed time current while nothing else re-renders it",
        time_goes_on,
    ),
    (
        "Activity marks > prefers-reduced-motion stops every primitive and leaves both marks readable",
        reduced_motion,
    ),
]);

const PROJECT: &str = "proj-mark-test";
const TASK: &str = "task-mark-test";
const SESSION: &str = "sess-mark-test";

/// An agent that has just asked something. A reason is code of the page, because it counts from the page's own time.
const ASKS_NOW: &str = "{ kind: 'permission', since: Date.now(), waitKind: 'question' }";

/// What the page begins with.
#[derive(Default)]
struct Start {
    activity: &'static str,
    /// Why the agent is in that state.
    reason: Option<&'static str>,
    /// The state of a Command Terminal. Only a running one gives its button in the bar a mark that moves.
    terminal: Option<&'static str>,
    /// The user's system asks for less motion.
    is_calm: bool,
}

#[track_caller]
fn launch(start: &Start) -> Page {
    let seed = fill(
        include_str!("seeds/activity_marks.js"),
        &[
            ("ACTIVITY", &json!(start.activity).to_string()),
            ("REASON", start.reason.unwrap_or("null")),
            ("TERMINAL_ACTIVITY", &json!(start.terminal).to_string()),
        ],
    );
    let how = Open {
        size: Some((1600, 1000)),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[&seed]);
    if start.is_calm {
        page.emulate_media(&Media {
            reduced_motion: "reduce".to_owned(),
            ..Media::default()
        });
    }
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// A page with a working agent and a working Command Terminal, so that both marks that move are there.
#[track_caller]
fn launch_working() -> Page {
    launch(&Start {
        activity: "thinking",
        terminal: Some("thinking"),
        ..Start::default()
    })
}

/// The mark of this name on the card.
fn named_mark(page: &Page, name: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{TASK}"] [data-mark="{name}"]"#))
}

/// The mark on the card, whichever it is.
fn card_mark(page: &Page) -> Locator {
    page.locator(&format!(r#"[data-task-id="{TASK}"] svg[data-mark]"#))
}

fn terminal_mark(page: &Page) -> Locator {
    page.get_by_test_id("board-command-terminal-icon")
}

/// One property of an element as it is now. A look is always part of a `poll`, which finds the element anew each time: one that the
/// board has just taken out of the page has an empty text for each property.
#[track_caller]
fn style_of(element: &Locator, property: &str) -> Value {
    element.evaluate_with(
        "(node, property) => getComputedStyle(node)[property]",
        property,
    )
}

#[track_caller]
fn animation_of(element: &Locator) -> Value {
    element.evaluate(
        "(node) => {
          const style = getComputedStyle(node);
          return {
            name: style.animationName,
            duration: style.animationDuration,
            timing: style.animationTimingFunction,
            iteration: style.animationIterationCount,
          };
        }",
    )
}

/// Tells the page why the agent waits now, as the core does.
#[track_caller]
fn fire_wait(page: &Page, activity: &str, more: &Value) {
    page.evaluate_with(
        "([session, activity, more, project, task]) => {
          const reason = { kind: activity, since: Date.now(), ...more };
          window.__mockFireActivity?.(session, activity, reason, project, task);
        }",
        json!([SESSION, activity, more, PROJECT, TASK]),
    );
}

fn motion() {
    let page = launch_working();
    let mark = named_mark(&page, "agent-working");
    expect(&mark).timeout(15_000).to_be_visible();
    // The round mark turns. Chromium can do that without the page, and a dashed line that marches it cannot. With a march the mark
    // would still move here, and stand still each time the page is busy.
    let spin = mark.locator(".kng-spin");
    poll(|| animation_of(&spin)).to_be(json!({
        "name": "kng-activity-spin",
        "duration": "1.4s",
        "timing": "linear",
        "iteration": "infinite",
    }));

    // The mark of a terminal is not round, so its prompt blinks. With another time than the one above, the two would drift apart.
    let terminal = terminal_mark(&page);
    expect(&terminal)
        .timeout(10_000)
        .to_have_attribute("data-mark", "terminal-working");
    let blink = terminal.locator(".kng-blink");
    poll(|| animation_of(&blink)).to_be(json!({
        "name": "kng-activity-blink",
        "duration": "1.4s",
        "timing": "linear",
        "iteration": "infinite",
    }));

    // All of the prompt blinks and the outline does not. Less of it is too small to see, and a blinking outline takes away the color
    // that tells working from resting.
    expect(&terminal.locator(".kng-blink > path")).to_have_count(2);
    expect(&terminal.locator(".kng-blink rect")).to_have_count(0);
    let outline = terminal.locator("rect").first();
    poll(|| style_of(&outline, "animationName")).to_be("none");
}

/// A mark that is drawn anew goes on where the others are, because each one starts at the zero of the page's own time.
fn in_step() {
    let page = launch_working();
    expect(&named_mark(&page, "agent-working"))
        .timeout(15_000)
        .to_be_visible();
    expect(&terminal_mark(&page))
        .timeout(10_000)
        .to_have_attribute("data-mark", "terminal-working");
    // Both kinds of motion have to be there, or nothing would be compared.
    let motions = || {
        page.evaluate(
            "() => {
              const animated = Array.from(document.querySelectorAll('.kng-spin, .kng-march, .kng-blink'));
              const animations = animated.flatMap((node) => node.getAnimations());
              return {
                classes: [...new Set(animated.map((node) => node.getAttribute('class')))].sort(),
                unanchored: animations.filter((animation) => animation.startTime !== 0).length,
                phases: new Set(animations.map((animation) => String(animation.currentTime))).size,
              };
            }",
        )
    };
    poll(motions).to_be(json!({
        "classes": ["kng-blink", "kng-spin"],
        "unanchored": 0,
        "phases": 1,
    }));
}

/// The case before sees marks that were there from the start. This one is made later, when an agent goes from idle to working.
fn rebuilt_mark() {
    let page = launch(&Start {
        activity: "idle",
        ..Start::default()
    });
    let idle = named_mark(&page, "agent-idle");
    expect(&idle).timeout(15_000).to_be_visible();
    // Nothing moves yet.
    expect(&idle.locator(".kng-spin")).to_have_count(0);

    page.evaluate_with(
        "(session) => { window.__zustandStores.session.getState().updateActivity(session, 'thinking'); }",
        SESSION,
    );
    expect(&named_mark(&page, "agent-working"))
        .timeout(10_000)
        .to_be_visible();

    // A new animation starts at the time of the page as it is then. So a start of zero proves something only once that time is well
    // past zero, and only when there is an animation at all.
    let animation = || {
        page.evaluate_with(
            r#"(task) => {
              const node = document.querySelector(`[data-task-id="${task}"] [data-mark="agent-working"] .kng-spin`);
              if (!node) return null;
              const animations = node.getAnimations();
              return {
                documentTimeWellPastOrigin: (document.timeline.currentTime ?? 0) > 200,
                animationCount: animations.length,
                startTime: animations[0]?.startTime ?? null,
              };
            }"#,
            TASK,
        )
    };
    let wanted = json!({
        "documentTimeWellPastOrigin": true,
        "animationCount": 1,
        "startTime": 0,
    });
    poll(animation).until(|seen| matches(seen, &wanted));
}

/// The style is read and no box, because the window of a task is scaled, and every box in it with it.
fn sizes() {
    let page = launch(&Start {
        activity: "thinking",
        ..Start::default()
    });
    let mark = named_mark(&page, "agent-working");
    expect(&mark).timeout(15_000).to_be_visible();
    poll(|| style_of(&mark, "width")).to_be("16px");

    page.locator("text=Mark Test Task").first().click();
    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    let pause = dialog.locator(r#"button[aria-label="Pause session"]"#);
    let ring = pause.locator(r#"[data-mark="control-pause-working"]"#);
    expect(&ring).timeout(10_000).to_be_visible();
    // An agent that works has only this ring.
    expect(&pause.locator(r#"[data-mark="control-pause-idle"]"#)).to_have_count(0);
    poll(|| style_of(&ring, "width")).to_be("20px");
    // The place of the icon keeps its size, so the button does not change its own with the state.
    let slot = pause.locator("span.grid").first();
    poll(|| style_of(&slot, "width")).to_be("20px");
}

fn static_mark() {
    let page = launch(&Start {
        activity: "idle",
        ..Start::default()
    });
    let mark = named_mark(&page, "agent-idle");
    expect(&mark).timeout(15_000).to_be_visible();
    expect(&mark).to_have_attribute("data-rest", "static");
    expect(&mark.locator(".kng-march, .kng-spin")).to_have_count(0);
    // The idle mark gets its size in another place than the working one.
    poll(|| style_of(&mark, "width")).to_be("16px");
}

/// A card that waits for its user has a mark that says why. `drawn` is the name of the mark, and `words` a pattern for what a screen
/// reader says.
#[track_caller]
fn check_wait(start: &Start, drawn: &str, words: &str) {
    let page = launch(start);
    let mark = card_mark(&page);
    expect(&mark)
        .timeout(15_000)
        .to_have_attribute("data-mark", drawn);
    expect(&mark).to_have_attribute("data-rest", "static");
    expect(&mark.locator(".kng-march, .kng-spin, .kng-blink")).to_have_count(0);
    expect(&mark).to_have_class(pattern("text-attention", ""));
    expect(&mark).to_have_accessible_name(pattern(words, ""));
    poll(|| style_of(&mark, "width")).to_be("16px");
}

fn finished_turn() {
    let start = Start {
        activity: "idle",
        reason: Some("{ kind: 'idle', since: Date.now() - 180000 }"),
        ..Start::default()
    };
    check_wait(&start, "agent-idle", "^Idle for ");
}

fn stopped_card() {
    let start = Start {
        activity: "idle",
        reason: Some("{ kind: 'idle', since: Date.now() - 180000, stopped: true }"),
        ..Start::default()
    };
    check_wait(&start, "agent-stopped", "^Stopped$");
}

fn question() {
    let start = Start {
        activity: "permission",
        reason: Some("{ kind: 'permission', since: Date.now() - 120000, waitKind: 'question' }"),
        ..Start::default()
    };
    check_wait(&start, "agent-question", "^Asking you a question for ");
}

fn approval() {
    let start = Start {
        activity: "permission",
        reason: Some("{ kind: 'permission', since: Date.now() - 60000, waitKind: 'approval' }"),
        ..Start::default()
    };
    check_wait(&start, "agent-approval", "^Waiting for your approval for ");
}

/// Not every agent says what it waits for.
fn unknown_wait() {
    let start = Start {
        activity: "permission",
        reason: Some("{ kind: 'permission', since: Date.now() - 120000 }"),
        ..Start::default()
    };
    check_wait(&start, "agent-question", "^Waiting on you for ");
}

/// The agent was idle before the board looked at its rows, so that the card is stopped comes as a reason alone.
fn stopped_later() {
    let page = launch(&Start {
        activity: "idle",
        reason: Some("{ kind: 'idle', since: Date.now() }"),
        ..Start::default()
    });
    let mark = card_mark(&page);
    expect(&mark)
        .timeout(15_000)
        .to_have_attribute("data-mark", "agent-idle");
    fire_wait(&page, "idle", &json!({ "stopped": true }));
    expect(&mark).to_have_attribute("data-mark", "agent-stopped");
    expect(&mark).to_have_accessible_name("Stopped");
    mark.hover();
    expect(&mark).to_have_accessible_description("");
    expect(&page.get_by_role(&Role::of("tooltip"))).to_have_count(0);
}

fn question_to_approval() {
    let page = launch(&Start {
        activity: "permission",
        reason: Some(ASKS_NOW),
        ..Start::default()
    });
    let mark = card_mark(&page);
    expect(&mark)
        .timeout(15_000)
        .to_have_attribute("data-mark", "agent-question");
    fire_wait(&page, "permission", &json!({ "waitKind": "approval" }));
    expect(&mark).to_have_attribute("data-mark", "agent-approval");
    expect(&mark).to_have_accessible_name(pattern("^Waiting for your approval for ", ""));
}

/// Nothing draws a card anew while it waits, so its mark has to look at the time by itself.
fn time_goes_on() {
    set_timeout(45_000);
    let page = launch(&Start {
        activity: "permission",
        reason: Some(ASKS_NOW),
        ..Start::default()
    });
    let mark = card_mark(&page);
    expect(&mark)
        .timeout(15_000)
        .to_have_attribute("data-mark", "agent-question");
    expect(&mark)
        .timeout(15_000)
        .to_have_accessible_name(pattern(r"^Asking you a question for ([2-9]|\d{2,})s$", ""));
}

fn reduced_motion() {
    let page = launch(&Start {
        activity: "thinking",
        terminal: Some("thinking"),
        is_calm: true,
        ..Start::default()
    });

    let mark = named_mark(&page, "agent-working");
    expect(&mark).timeout(15_000).to_be_visible();
    // Each kind of motion has a rule of its own that stops it, so both are looked at.
    let spin = mark.locator(".kng-spin");
    poll(|| style_of(&spin, "animationName")).to_be("none");

    let terminal = terminal_mark(&page);
    expect(&terminal)
        .timeout(10_000)
        .to_have_attribute("data-mark", "terminal-working");
    let blink = terminal.locator(".kng-blink");
    poll(|| style_of(&blink, "animationName")).to_be("none");
    // The prompt has to rest where it can be seen, and not at the faint end of its blink. The group has the motion. A path in it says 1
    // whatever the group does.
    poll(|| style_of(&blink, "opacity")).to_be("1");

    expect(&terminal).to_have_attribute("data-rest", "static");
    let outline = terminal.locator("rect").first();
    poll(|| style_of(&outline, "strokeDasharray")).to_be("none");
}
