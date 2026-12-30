//! The pointer that the player draws: the dot of the brand, a ring where a press fell, and its size and tone.
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::cycles::{RATE, is_playing, open_loop, rate_script, set_rate};
use crate::expect::{expect, poll};
use crate::frame::{Demo, READY, expect_no_errors};
use crate::locator::Find;
use crate::runner::{File, MadeCase};

pub const FILE: File = File::made(cases).lasting(Duration::from_secs(90));

const DOT: &str = "[data-demo-cursor] svg[data-pointer=\"dot\"]";

fn cases() -> Vec<MadeCase> {
    let mut cases = vec![MadeCase::new(
        "the pointer is the package's dot, and each press leaves its ring where it landed",
        ring_stays,
    )];
    for (scene, note, check) in [
        (
            "card-drag",
            "a held pose press and a cut reset drag are unpaced and draw no ring",
            unpaced as fn(&Presses),
        ),
        ("board-filter", "every paced press draws one ring", |_| ()),
        (
            "command-terminal-tiled",
            "a double-click is two presses and leaves two rings",
            double,
        ),
    ] {
        cases.push(MadeCase::new(
            format!("{scene}: one ring per in-view press and none otherwise ({note})"),
            move || one_ring_each(scene, check),
        ));
    }
    let more: [(&str, fn()); 3] = [
        (
            "the host's scale sizes the pointer, and only the parent is heard",
            scale_of_the_host,
        ),
        (
            "the pointer is cream over a terminal and ink over a light panel on a light theme",
            tone,
        ),
        (
            "a held drag holds the core pressed, and a released pointer is at rest",
            pressed_core,
        ),
    ];
    cases.extend(more.map(|(name, test)| MadeCase::new(name, test)));
    cases
}

#[track_caller]
fn ends_a_cycle(demo: &Demo) {
    expect(&demo.root())
        .timeout(75_000)
        .to_have_attribute("data-demo-cycles", "1");
}

/// Looks at each new ring, and again 300 ms later. A ring is drawn for 450 ms, and the pointer is on its way again by then.
const WATCHES_RINGS: &str = r#"window.__rings = [];
window.__firstRing = null;
const middle = (element) => { const box = element.getBoundingClientRect(); return [box.x + box.width / 2, box.y + box.height / 2]; };
new MutationObserver((records) => {
  for (const node of records.flatMap((record) => [...record.addedNodes])) {
    if (!(node instanceof SVGSVGElement) || node.getAttribute('data-pointer') !== 'ring') continue;
    window.__firstRing ??= node;
    const pill = document.querySelector('[data-testid="filter-priority"][data-priority="3"]')?.getBoundingClientRect();
    if (!pill) continue;
    const ring = { isInCursor: node.closest('[data-demo-cursor]') !== null, at: middle(node), pill: [pill.left, pill.top, pill.right, pill.bottom] };
    setTimeout(() => {
      if (!document.querySelector('[data-demo-cursor] svg[data-pointer="dot"]')) return;
      window.__rings.push({ ...ring, later: node.isConnected ? middle(node) : null });
    }, 300);
  }
}).observe(document, { subtree: true, childList: true });"#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ring {
    is_in_cursor: bool,
    at: (f64, f64),
    /// Left, top, right and bottom of what was pressed.
    pill: [f64; 4],
    later: Option<(f64, f64)>,
}

fn ring_stays() {
    let demo = Demo::open();
    demo.page.add_init_script(WATCHES_RINGS);
    set_rate(&demo, f64::from(RATE));
    demo.goto_ready(&[
        ("view", "board-filter"),
        ("embed", "1"),
        ("loop", "1"),
        ("theme", "rust"),
    ]);
    is_playing(&demo);
    let dot = demo.page.locator(DOT);
    expect(&dot).to_have_count(1);
    for part in ["core", "halo"] {
        expect(&dot.locator(&format!("[data-part=\"{part}\"]"))).to_have_count(1);
    }
    // The arrow it once had was a path.
    expect(&demo.page.locator("[data-demo-cursor] path")).to_have_count(0);
    let rings = poll(|| -> Vec<Ring> { demo.page.read("() => window.__rings", Value::Null) })
        .timeout(30_000)
        .until(|rings| !rings.is_empty());
    let ring = &rings[0];
    assert!(ring.is_in_cursor, "the veil would not cover it");
    let ((x, y), [left, top, right, bottom]) = (ring.at, ring.pill);
    let is_on_pill = (left..=right).contains(&x) && (top..=bottom).contains(&y);
    assert!(is_on_pill, "{ring:?}");
    let later = ring.later.expect("the ring is still there");
    let has_moved = (later.0 - x).abs() >= 1.0 || (later.1 - y).abs() >= 1.0;
    assert!(!has_moved, "{ring:?}");
    // Else a frame in its loop would gather them.
    poll(|| demo.page.evaluate("() => window.__firstRing.isConnected")).to_be(json!(false));
    expect_no_errors();
}

/// The player's own events are told from a visitor's by `isTrusted`. A ring comes in the same task as its press.
const COUNTS_PRESSES: &str = "const presses = window.__presses = { all: 0, inView: 0, rings: 0, hiddenRings: 0, doubles: 0 };
const isInView = () => {
  const root = document.documentElement;
  return root.getAttribute('data-demo-choreography') === 'playing' && !root.hasAttribute('data-demo-cut');
};
document.addEventListener('pointerdown', (event) => {
  if (event.isTrusted) return;
  presses.all += 1;
  if (isInView()) presses.inView += 1;
}, true);
document.addEventListener('dblclick', (event) => { if (!event.isTrusted) presses.doubles += 1; }, true);
new MutationObserver((records) => {
  for (const node of records.flatMap((record) => [...record.addedNodes])) {
    if (node instanceof SVGSVGElement && node.getAttribute('data-pointer') === 'ring') presses[isInView() ? 'rings' : 'hiddenRings'] += 1;
  }
}).observe(document, { subtree: true, childList: true });";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Presses {
    all: u32,
    in_view: u32,
    rings: u32,
    hidden_rings: u32,
    doubles: u32,
}

/// The pose and the way back press at once, and nobody is meant to see it.
fn unpaced(presses: &Presses) {
    assert!(presses.all > presses.in_view, "{presses:?}");
}

fn double(presses: &Presses) {
    assert!(presses.doubles > 0, "{presses:?}");
    assert!(presses.in_view >= 2 * presses.doubles, "{presses:?}");
}

fn one_ring_each(scene: &str, check: fn(&Presses)) {
    let demo = Demo::open();
    demo.page.add_init_script(COUNTS_PRESSES);
    open_loop(&demo, scene);
    ends_a_cycle(&demo);
    let presses: Presses = demo.page.read("() => window.__presses", Value::Null);
    assert!(presses.in_view > 0, "{presses:?}");
    assert_eq!(presses.rings, presses.in_view, "{presses:?}");
    assert_eq!(presses.hidden_rings, 0, "{presses:?}");
    check(&presses);
    expect_no_errors();
}

/// The site draws a frame smaller than it is, and tells it by how much. The pointer then stays as large as elsewhere on the page.
fn scale_of_the_host() {
    let demo = Demo::open();
    // The frame is another site than its host here, so a script of the page does not reach it.
    demo.server.begin_page_with(&rate_script(f64::from(RATE)));
    let address = demo.address(&[("view", "board-filter"), ("embed", "1"), ("loop", "1")]);
    demo.host_address(&address);
    let root = demo.hosted().locator("html");
    expect(&root)
        .timeout(READY)
        .to_have_attribute("data-demo-ready", "1");
    let scale = || root.evaluate("(root) => root.style.getPropertyValue('--demo-pointer-scale')");
    let post = |message: Value| {
        demo.page.evaluate_with(
            "(message) => { document.getElementById('demo').contentWindow.postMessage(message, '*'); }",
            message,
        );
    };
    let says = |scale: f64| json!({ "type": "kangentic-demo-scale", "scale": scale });
    post(says(1.0));
    poll(scale).to_be(json!("1"));
    // Messages come in their order, so when the last one is there the frame has read them all.
    root.evaluate(
        "() => { window.addEventListener('message', ({ data }) => { if (data?.type === 'test-last') window.__isLast = true; }); }",
    );
    // From the frame itself, which is not its host, and then two sizes that make no sense.
    root.evaluate(
        "() => { window.postMessage({ type: 'kangentic-demo-scale', scale: 0.5 }, '*'); }",
    );
    post(says(0.0));
    post(says(9.0));
    post(json!({ "type": "test-last" }));
    poll(|| root.evaluate("() => window.__isLast === true")).to_be(json!(true));
    assert_eq!(scale(), "1");
    post(says(0.5));
    poll(scale).to_be(json!("0.5"));
    let dot = demo.hosted().locator(DOT);
    expect(&dot).timeout(15_000).to_have_count(1);
    // Its box has 28 pixels.
    poll(|| dot.evaluate("(dot) => Math.round(dot.getBoundingClientRect().width)"))
        .to_be(json!(56));
    expect_no_errors();
}

/// Counts drawn frames by the tone of the dot and whether it is well inside of a terminal.
const COUNTS_TONES: &str = "const tones = window.__tones = {};
(function look() {
  const cursor = document.querySelector('[data-demo-cursor]');
  const dot = cursor?.querySelector('svg[data-pointer=\"dot\"]')?.getBoundingClientRect();
  if (dot && cursor.style.opacity === '1') {
    const [x, y] = [dot.x + dot.width / 2, dot.y + dot.height / 2];
    const isInside = [...document.querySelectorAll('.xterm')].map((terminal) => terminal.getBoundingClientRect())
      .some((area) => x > area.left + 40 && x < area.right - 40 && y > area.top + 40 && y < area.bottom - 40);
    const name = `${cursor.getAttribute('data-tone')} ${isInside ? 'inside' : 'outside'}`;
    tones[name] = (tones[name] ?? 0) + 1;
  }
  requestAnimationFrame(look);
})();";

/// The panels of this theme are light and its terminals are black, so one tone would vanish over one of them.
fn tone() {
    let demo = Demo::open();
    demo.page.add_init_script(COUNTS_TONES);
    set_rate(&demo, f64::from(RATE));
    demo.goto_ready(&[
        ("view", "command-terminal-tiled"),
        ("embed", "1"),
        ("loop", "1"),
        ("theme", "clay"),
    ]);
    ends_a_cycle(&demo);
    let tones = demo.page.evaluate("() => window.__tones");
    let count = |name: &str| tones[name].as_u64().unwrap_or(0);
    assert!(count("ink outside") > 0, "{tones}");
    assert!(count("cream inside") > 0, "{tones}");
    // The tone fades over as the dot crosses an edge.
    assert!(count("ink inside") <= 2, "{tones}");
    expect_no_errors();
}

/// The size of the dot's core at each move of the player, and when the frame rests for the first time.
const WATCHES_THE_CORE: &str = r#"const cores = window.__cores = { pressed: [], released: [], atRest: [] };
const size = () => {
  const core = document.querySelector('[data-demo-cursor] [data-part="core"]');
  if (!core) return null;
  const { transform } = getComputedStyle(core);
  return transform === 'none' ? 1 : new DOMMatrix(transform).a;
};
document.addEventListener('pointermove', (event) => {
  const now = size();
  if (!event.isTrusted && now !== null) cores[(event.buttons & 1) === 1 ? 'pressed' : 'released'].push(now);
}, true);
new MutationObserver(() => {
  const root = document.documentElement;
  if (cores.atRest.length > 0 || root.getAttribute('data-demo-choreography') !== 'rest' || root.getAttribute('data-demo-cycles') !== '0') return;
  const now = size();
  if (now !== null) cores.atRest.push(now);
}).observe(document, { subtree: true, attributes: true, attributeFilter: ['data-demo-choreography'] });"#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cores {
    pressed: Vec<f64>,
    released: Vec<f64>,
    at_rest: Vec<f64>,
}

/// The pose holds a card before the pointer is there. The cycle drops it, and carries it back.
fn pressed_core() {
    let demo = Demo::open();
    demo.page.add_init_script(WATCHES_THE_CORE);
    open_loop(&demo, "card-drag");
    ends_a_cycle(&demo);
    let cores: Cores = demo.page.read("() => window.__cores", Value::Null);
    // It is drawn pressed from the start, and does not get there.
    assert_eq!(cores.at_rest, [0.7], "{cores:?}");
    for (sizes, wanted) in [(&cores.pressed, 0.7), (&cores.released, 1.0)] {
        assert!(!sizes.is_empty(), "{cores:?}");
        let is_right = |size: &f64| (size - wanted).abs() <= 0.01;
        assert!(sizes.iter().all(is_right), "{sizes:?} and not {wanted}");
    }
    expect_no_errors();
}
