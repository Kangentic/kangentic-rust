//! A scene whose story is a change ends on a cut: the frame fades out, all is put back behind the veil, and it fades in again.
//!
//! A visitor never sees that a change is undone. So each change is noted with what covered the frame when it came.
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::cycles::{ends_first_cycle, first_cycle, has_not_stopped, has_step, name, open_loop};
use crate::expect::{expect, poll};
use crate::frame::{Demo, expect_no_errors};
use crate::locator::Find;
use crate::runner::{File, MadeCase};
use crate::scenes::scenes;
use crate::steps::set_timeout;

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(90));

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![
        MadeCase::new(
            "a cut fades the frame out, puts the edit back behind the veil, and fades in at rest",
            typed_title,
        ),
        MadeCase::new("the registry carries cuts to check", || {
            assert!(with_a_cut().count() > 1);
        }),
    ];
    for scene in with_a_cut() {
        cases.push(MadeCase::new(
            format!(
                "view={} puts its edit back only behind an opaque veil, and fades in on a settled frame",
                name(scene)
            ),
            move || puts_back(scene),
        ));
    }
    cases
}

fn with_a_cut() -> impl Iterator<Item = &'static Value> {
    scenes().filter(|scene| has_step(scene, "cut"))
}

/// What lies over the frame at a moment. Both numbers are `none` as long as the thing is not there.
const COVER: &str = "const cover = () => {
  const veil = document.querySelector('[data-demo-veil]');
  return {
    veil: veil ? getComputedStyle(veil).opacity : 'none',
    cursor: document.querySelector('[data-demo-cursor]')?.style.opacity ?? 'none',
  };
};";

/// The next cycle types the title again half a second later, so the end of the first one is looked at in the page.
const NOTES_THE_TITLE: &str = "const edits = [];
document.addEventListener('input', (event) => {
  if (event.target.placeholder === 'Task title') edits.push({ kind: event.inputType, ...cover() });
}, true);
new MutationObserver((_, observer) => {
  const root = document.documentElement;
  if (root.getAttribute('data-demo-cycles') !== '1') return;
  observer.disconnect();
  window.__end = {
    state: root.getAttribute('data-demo-choreography'),
    veil: cover().veil,
    title: document.querySelector('[data-testid=\"new-task-dialog\"] input[placeholder=\"Task title\"]')?.value ?? null,
    edits,
  };
}).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-demo-cycles'] });";

#[derive(Debug, Deserialize)]
struct Edit {
    kind: String,
    veil: String,
    cursor: String,
}

#[derive(Debug, Deserialize)]
struct End {
    state: Option<String>,
    veil: String,
    title: Option<String>,
    edits: Vec<Edit>,
}

fn typed_title() {
    let demo = Demo::open();
    let script = format!("(() => {{ {COVER} {NOTES_THE_TITLE} }})();");
    demo.page.add_init_script(&script);
    open_loop(&demo, "new-task");
    let end = poll(|| -> Option<End> { demo.page.read("() => window.__end ?? null", Value::Null) })
        .timeout(60_000)
        .until(Option::is_some)
        .expect("the end of a cycle");
    let of_kind = |kind: &str| -> Vec<&Edit> {
        let edits: Vec<&Edit> = end.edits.iter().filter(|edit| edit.kind == kind).collect();
        assert!(!edits.is_empty(), "there is no {kind}");
        edits
    };
    for edit in of_kind("insertText") {
        assert!(["none", "0"].contains(&edit.veil.as_str()), "{edit:?}");
    }
    for edit in of_kind("deleteContentBackward") {
        assert_eq!((edit.veil.as_str(), edit.cursor.as_str()), ("1", "0"));
    }
    let shown = (
        end.state.as_deref(),
        end.veil.as_str(),
        end.title.as_deref(),
    );
    assert_eq!(shown, (Some("rest"), "0", Some("")));
    expect_no_errors();
}

/// All that a visitor could see: a value, a switch, a choice, and a card, a dialog or a menu that comes or goes. Terminals and the parts
/// of the player are left out. The place of a window is in its `style`. A dropped card still flies for a moment, inside of a wrapper.
const NOTES_EACH_CHANGE: &str = r#"const changes = window.__changes = [];
const phases = window.__phases = [];
const now = (what) => ({ what, phase: document.documentElement.getAttribute('data-demo-cut') ?? 'none', isMark: false, ...cover() });
const nameOf = (node) => node.getAttribute?.('data-testid') ?? node.getAttribute?.('data-task-id') ?? node.nodeName;
const isOurs = (node) => node instanceof Element && node.closest('[data-demo-veil], [data-demo-cursor], .xterm') !== null;
const isShown = (node) => node instanceof Element && (
  node.matches('[data-task-id], [role="dialog"], [role="menu"], [data-dismissable-layer], .drag-overlay') || node.querySelector('.drag-overlay') !== null
);
for (const type of ['input', 'change']) {
  document.addEventListener(type, (event) => { if (!isOurs(event.target)) changes.push(now(`${type} ${nameOf(event.target)}`)); }, true);
}
new MutationObserver((records) => {
  for (const { target, type, attributeName, addedNodes, removedNodes } of records) {
    if (target === document.documentElement && attributeName === 'data-demo-cut') {
      phases.push(now(document.querySelector('.drag-overlay') ? 'a card still flies' : 'phase'));
    } else if (isOurs(target) || (attributeName === 'style' && !target.matches('[data-testid^="window-frame-"]'))) {
      continue;
    } else if (type === 'attributes') {
      changes.push({ ...now(`${attributeName} ${nameOf(target)}`), isMark: attributeName === 'data-mark' });
    } else {
      for (const node of [...addedNodes, ...removedNodes]) {
        if (isShown(node)) changes.push(now(`${addedNodes.length > 0 ? 'added' : 'removed'} ${nameOf(node)}`));
      }
    }
  }
}).observe(document, {
  subtree: true,
  childList: true,
  attributes: true,
  attributeFilter: ['data-demo-cut', 'aria-checked', 'aria-pressed', 'aria-selected', 'aria-expanded', 'checked', 'disabled', 'data-selected', 'style', 'data-mark'],
});"#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    what: String,
    phase: String,
    veil: String,
    cursor: String,
    /// The mark of a session changes with the session's own clock, so it may do that at any moment.
    is_mark: bool,
}

impl Change {
    fn is_covered(&self) -> bool {
        self.veil == "1" && self.cursor == "0"
    }
}

fn puts_back(scene: &'static Value) {
    set_timeout(first_cycle(scene) + 30_000);
    let demo = Demo::open();
    let script = format!("(() => {{ {COVER} {NOTES_EACH_CHANGE} }})();");
    demo.page.add_init_script(&script);
    open_loop(&demo, name(scene));
    ends_first_cycle(&demo, scene);
    let (changes, phases): (Vec<Change>, Vec<Change>) = demo
        .page
        .read("() => [window.__changes, window.__phases]", Value::Null);
    let order: Vec<&str> = phases.iter().map(|one| one.phase.as_str()).collect();
    assert_eq!(order.get(..4), Some(&["out", "reset", "in", "none"][..]));
    assert!(phases[1].is_covered(), "{:?}", phases[1]);
    assert_eq!(phases[2].what, "phase", "the frame fades in too early");

    let of_phase = |phase: &'static str| changes.iter().filter(move |one| one.phase == phase);
    assert!(of_phase("reset").count() > 0, "nothing is put back");
    let in_view: Vec<&Change> = of_phase("reset").filter(|one| !one.is_covered()).collect();
    assert!(in_view.is_empty(), "{in_view:#?}");
    let late: Vec<&Change> = of_phase("in").filter(|one| !one.is_mark).collect();
    assert!(late.is_empty(), "{late:#?}");
    expect(&demo.page.locator("[data-demo-veil]")).to_have_css("opacity", "0");
    has_not_stopped(&demo);
    expect_no_errors();
}
