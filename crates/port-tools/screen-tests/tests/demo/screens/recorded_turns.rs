//! What a scene sends to an agent plays the recorded answer to just that text, and the cut takes it back.
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::cycles::{first_cycle, open_loop};
use crate::expect::{expect, poll};
use crate::frame::{Demo, expect_no_errors};
use crate::locator::Find;
use crate::runner::File;
use crate::scenes::{fixture, id, scene};
use crate::steps::{pause, set_timeout};
use crate::terminals::plain;

pub const FILE: File = File::free(&[
    (
        "view=browser sends its recorded note: the payload reaches the agent, it goes to work, and the cut takes it back",
        note_of_the_browser,
    ),
    (
        "view=workflow-create types its recorded request: the agent asks, plans, the plan lands, and the cut deletes the draft",
        request_for_a_workflow,
    ),
    (
        "view=workflow-create plays nothing for a key that is not the request's next one, or an Enter before the whole request is typed",
        other_keys,
    ),
    (
        "a still of view=browser paints the frame its Send starts from, and fetches nothing for it",
        still_before_the_note,
    ),
    (
        "the browser scene's guest page is the size its recorded Send was captured at",
        size_of_the_guest,
    ),
])
.lasting(Duration::from_secs(90));

/// Keeps what each terminal gets, with the phase of the cut at that moment.
const KEEPS_ALL_TEXT: &str =
    "const phase = () => document.documentElement.getAttribute('data-demo-cut') ?? 'none';
const texts = window.__texts = [];
window.__mockDataListeners = [(id, data) => { texts.push([phase(), id, data]); }];";

#[derive(Debug, Deserialize)]
struct Text {
    phase: String,
    session: String,
    data: String,
}

/// The texts of one phase, put together.
fn joined<'a>(texts: impl IntoIterator<Item = &'a Text>, phase: &str) -> String {
    let texts = texts.into_iter().filter(|text| text.phase == phase);
    texts.map(|text| text.data.as_str()).collect()
}

/// The button turns to working when the agent takes the Enter. By then the terminal has shown what was sent.
fn note_of_the_browser() {
    let demo = Demo::open();
    demo.page.add_init_script(&format!(
        "(() => {{ {KEEPS_ALL_TEXT}
          const marks = window.__marks = [];
          new MutationObserver((records) => {{
            for (const {{ target }} of records) {{
              if (target.closest('button[aria-label=\"Pause session\"]')) marks.push([phase(), target.getAttribute('data-mark') ?? '', texts.length]);
            }}
          }}).observe(document, {{ subtree: true, attributes: true, attributeFilter: ['data-mark'] }});
        }})();"
    ));
    open_loop(&demo, "browser");
    expect(&demo.root())
        .timeout(60_000)
        .to_have_attribute("data-demo-cycles", "1");
    let (texts, marks): (Vec<Text>, Vec<(String, String, usize)>) = demo
        .page
        .read("() => [window.__texts, window.__marks]", Value::Null);
    let session = id("SESSION_MIDDLEWARE");
    let of_agent = || texts.iter().filter(|text| text.session == session);

    let sent = plain(&joined(of_agent(), "none"));
    assert!(sent.contains("<browser_context>"), "{sent}");
    let names_a_picture: bool = demo.page.read(
        r"(text) => /captures[\\/]capture-\d+\.png/.test(text)",
        &sent,
    );
    assert!(names_a_picture, "{sent}");

    // Two of the first cycle. The next one may be typing already.
    let flips: Vec<(&str, &str)> = marks
        .iter()
        .map(|(phase, mark, _)| (mark.as_str(), phase.as_str()))
        .collect();
    let wanted = [
        ("control-pause-working", "none"),
        ("control-pause-idle", "reset"),
    ];
    assert_eq!(flips.get(..2), Some(&wanted[..]));
    let before = texts[..marks[0].2].iter();
    let before = before.filter(|text| text.session == session);
    let before: String = before.map(|text| text.data.as_str()).collect();
    assert!(plain(&before).contains("<browser_context>"), "{before}");

    let back = joined(of_agent(), "reset");
    assert!(!back.is_empty(), "the terminal keeps what was sent");
    assert!(!plain(&back).contains("browser_context"), "{back}");
    assert!(!of_agent().any(|text| text.phase == "in"));
    expect_no_errors();
}

/// The planned cards go with the cut, and the next cycle leaves the list soon. So both are looked at in the page.
const LOOKS_AT_THE_WORKFLOW: &str = r#"const states = [];
new MutationObserver((records) => {
  for (const { target } of records) {
    if (target.getAttribute('data-testid') === 'workflow-agent-pane') states.push([phase(), target.getAttribute('data-agent-state') ?? '']);
  }
}).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-agent-state'] });
const textOf = (element) => element.textContent.replace(/\s+/g, ' ').trim();
const all = (selector, inside = document) => [...inside.querySelectorAll(selector)];
const cards = () => all('[data-testid="workflow-canvas-card"]').length;
let picked = null;
new MutationObserver((_, observer) => {
  const task = document.querySelector(`[data-workflow-task-key="${key}"][data-selected="true"]`);
  if (picked === null && task) {
    const { width, height } = task.getBoundingClientRect();
    picked = [cards(), width > 0 && height > 0 && getComputedStyle(task).visibility !== 'hidden'];
  }
  const root = document.documentElement;
  if (root.getAttribute('data-demo-cycles') !== '1') return;
  observer.disconnect();
  const finished = all('[data-testid="workflows-finished"] [data-testid="workflows-row"]')
    .filter((row) => textOf(row).includes('Bump the language toolchains'));
  window.__end = {
    picked,
    state: root.getAttribute('data-demo-choreography'),
    projects: finished.flatMap((row) => all('[data-testid="workflows-row-project"]', row).map(textOf)),
    rows: all('[data-testid="workflows-row"]').map(textOf),
    cards: cards(),
    texts: texts.slice(),
    states,
  };
}).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-selected', 'data-demo-cycles'] });"#;

#[derive(Debug, Deserialize)]
struct End {
    /// The cards on the canvas when the header task was picked, and whether that one could be seen.
    picked: Option<(usize, bool)>,
    state: Option<String>,
    projects: Vec<String>,
    rows: Vec<String>,
    cards: usize,
    texts: Vec<Text>,
    states: Vec<(String, String)>,
}

fn request_for_a_workflow() {
    let limit = first_cycle(scene("workflow-create"));
    set_timeout(limit + 30_000);
    let demo = Demo::open();
    let key = json!(id("PLANNED_HEADER_TOGGLE"));
    demo.page.add_init_script(&format!(
        "(() => {{ const key = {key}; {KEEPS_ALL_TEXT} {LOOKS_AT_THE_WORKFLOW} }})();"
    ));
    open_loop(&demo, "workflow-create");
    let end = poll(|| -> Option<End> { demo.page.read("() => window.__end ?? null", Value::Null) })
        .timeout(limit)
        .until(Option::is_some)
        .expect("the end of a cycle");
    assert_eq!(end.picked, Some((3, true)), "the plan on the canvas");
    assert_eq!(end.state.as_deref(), Some("rest"));
    // The tasks of the finished one are on two projects.
    assert_eq!(end.projects, ["spring-petclinic", "online-boutique"]);
    // The draft is gone, and the list is as it was.
    assert_eq!(end.rows.len(), 4, "{:?}", end.rows);
    let is_draft = |row: &String| row.to_lowercase().contains("dark mode");
    assert!(!end.rows.iter().any(is_draft), "{:?}", end.rows);
    assert_eq!(end.cards, 0);

    let states = end.states.iter().filter(|(phase, _)| phase == "none");
    let states: Vec<&str> = states.map(|(_, state)| state.as_str()).collect();
    let asks = states.iter().position(|state| *state == "waiting");
    let asks = asks.unwrap_or_else(|| panic!("it never waits: {states:?}"));
    assert!(states[asks..].contains(&"working"), "{states:?}");

    let request = id("WORKFLOW_DARK_MODE_REQUEST");
    assert!(request.contains("choice to the user's account."));
    let raw = joined(&end.texts, "none");
    // The answer has these words too. Only the field in which they are typed moves the cursor over each space.
    let typed = "choice\u{1b}[1Cto\u{1b}[1Cthe\u{1b}[1Cuser's\u{1b}[1Cac";
    assert!(raw.contains(typed), "the request was not echoed");
    let shown = plain(&raw);
    assert!(shown.contains("account."), "the last word of the request");
    assert!(
        shown.contains("kangentic_save_workflow"),
        "no plan is saved"
    );
    assert!(!end.texts.iter().any(|text| text.phase == "in"));
    expect_no_errors();
}

/// A visitor types by hand here. Without the right key at the end, a terminal that never answers would pass.
fn other_keys() {
    set_timeout(120_000);
    let demo = Demo::open();
    demo.page
        .add_init_script(&format!("(() => {{ {KEEPS_ALL_TEXT} }})();"));
    demo.goto_ready(&[("view", "workflow-create"), ("embed", "1")]);
    demo.page.get_by_test_id("app-rail-workflows").click();
    demo.page.get_by_test_id("workflows-new").click();
    let project = id("PROJECT_CONTOSO");
    let project =
        format!("[data-testid=\"workflows-new-menu-project\"][data-project-id=\"{project}\"]");
    demo.page.locator(&project).click();
    let pane = demo.page.get_by_test_id("workflow-agent-pane");
    expect(&pane)
        .timeout(60_000)
        .to_have_attribute("data-agent-state", "waiting");
    let length = || -> usize {
        demo.page.read(
            "() => window.__texts.reduce((sum, [, , data]) => sum + data.length, 0)",
            Value::Null,
        )
    };
    // It waits a little before the last of its question has come.
    let mut last = None;
    let mut same = 0;
    let asked = poll(|| {
        let now = length();
        same = if last == Some(now) { same + 1 } else { 0 };
        last = Some(now);
        (same, now)
    })
    .pauses(&[500])
    .timeout(30_000)
    .until(|(same, _)| *same >= 3)
    .1;
    assert!(asked > 0, "there is no question");

    let request = id("WORKFLOW_DARK_MODE_REQUEST");
    let (first, _) = request.split_at(1);
    let wrong = if first == "z" { "q" } else { "z" };
    let terminal = demo.page.locator(id("WORKFLOW_AGENT_TERMINAL"));
    terminal.locator(".xterm-helper-textarea").focus();
    demo.page.type_text(wrong);
    demo.page.press("Enter");
    // An echo would come within a moment.
    pause(1_500);
    assert_eq!(length(), asked, "the wrong key plays something");
    expect(&pane).to_have_attribute("data-agent-state", "waiting");
    demo.page.type_text(first);
    poll(length).until(|now| *now > asked);
    expect(&pane).to_have_attribute("data-agent-state", "waiting");
    expect_no_errors();
}

fn still_before_the_note() {
    let demo = Demo::open();
    let asked = demo.requests();
    demo.goto_ready(&[("view", "browser"), ("embed", "1"), ("still", "1")]);
    let painted = poll(|| -> String {
        let frame: String = demo.page.read(
            "(session) => window.__demoPainted?.[session]?.frame ?? ''",
            id("SESSION_MIDDLEWARE"),
        );
        plain(&frame)
    })
    .timeout(15_000)
    .until(|frame| frame.contains("rate-limit.ts"));
    assert!(!painted.contains("browser_context"), "{painted}");
    assert_eq!(asked.containing("/recordings/"), [""; 0]);
    expect_no_errors();
}

/// The agent was given a picture of the page in this size. In another one a visitor would send something else.
fn size_of_the_guest() {
    let sends = fixture("manifest.json");
    let sends = sends["browserSends"].as_array().expect("the sends");
    let session = id("SESSION_MIDDLEWARE");
    let send = sends.iter().find(|send| send["sessionId"] == session);
    let size = &send.expect("the one of this session")["guestSize"];
    let demo = Demo::open();
    demo.goto_ready(&[("view", "browser"), ("embed", "1"), ("still", "1")]);
    let guest = demo
        .page
        .locator("[data-testid=\"browser-webview\"] iframe");
    poll(|| guest.evaluate("(guest) => [guest.clientWidth, guest.clientHeight]"))
        .to_be(json!([size["width"], size["height"]]));
    expect_no_errors();
}
