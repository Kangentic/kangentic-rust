//! What a visitor's browser extension adds stays out of the frame. The stand-in for the webview tag runs the app's scripts in its guest,
//! as Electron does.
use std::time::Duration;

use serde_json::{Value, json};

use crate::expect::{expect, poll};
use crate::frame::{Demo, expect_no_errors};
use crate::locator::Find;
use crate::runner::File;
use crate::steps::must;

pub const FILE: File = File::free(&[
    (
        "an extension's nodes are hidden and every text field carries the opt-outs",
        nodes_in_the_frame,
    ),
    (
        "an extension's node in the Browser pane's guest page is hidden",
        node_in_the_guest,
    ),
    (
        "the webview shim runs scripts in the guest, answers a reload's pending call, and the layer is redrawn unswept",
        scripts_in_the_guest,
    ),
])
.lasting(Duration::from_secs(30));

/// The words with which each vendor's extension lets a field be. `boot.js` puts them on every text field.
const OPT_OUTS: [(&str, &str); 7] = [
    ("data-gramm", "false"),
    ("data-gramm_editor", "false"),
    ("data-enable-grammarly", "false"),
    ("data-lt-active", "false"),
    ("data-1p-ignore", ""),
    ("data-bwignore", "true"),
    ("data-form-type", "other"),
];

/// This frame and all that lie in it.
fn with_children(tree: &Value) -> Vec<&Value> {
    let children = tree["childFrames"].as_array();
    let below = children.into_iter().flatten().flat_map(with_children);
    std::iter::once(&tree["frame"]).chain(below).collect()
}

/// Runs a script as an extension does: in a world of its own, so nothing it makes goes through the code of the page. It runs in the
/// frame whose address has these words in it, or in the page itself.
#[track_caller]
fn run_as_extension(demo: &Demo, address: Option<&str>, script: &str) {
    let engine = demo.page.engine();
    let tree = must("the frames", engine.send("Page.getFrameTree", json!({})));
    let frames = with_children(&tree["frameTree"]);
    let has_words = |frame: &&&Value| {
        address.is_none_or(|words| frame["url"].as_str().is_some_and(|url| url.contains(words)))
    };
    let frame = frames.iter().find(has_words).expect("the frame is there");
    let world = json!({ "frameId": frame["id"], "worldName": "demo-extension-probe" });
    let world = must("a world", engine.send("Page.createIsolatedWorld", world));
    let script = json!({ "expression": script, "contextId": world["executionContextId"] });
    let answer = must("its script", engine.send("Runtime.evaluate", script));
    assert_eq!(answer["exceptionDetails"], Value::Null, "the script threw");
}

fn nodes_in_the_frame() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "new-task"), ("embed", "1"), ("still", "1")]);
    expect(&demo.root()).to_have_attribute("translate", "no");
    let (count, without): (usize, Vec<Value>) = demo.page.read(
        "(optOuts) => {
          const fields = [...document.querySelectorAll('input, textarea, [contenteditable]:not([contenteditable=\"false\"])')];
          const all = fields.map((field) => ({
            field: field.getAttribute('data-testid') ?? field.getAttribute('placeholder') ?? field.localName,
            missing: optOuts.filter(([name, value]) => field.getAttribute(name) !== value).map(([name]) => name),
          }));
          return [all.length, all.filter((entry) => entry.missing.length > 0)];
        }",
        OPT_OUTS,
    );
    // The title, the description and the labels of the dialog at least.
    assert!(count >= 3, "only {count} text fields are there");
    assert!(without.is_empty(), "{without:?}");

    // Grammarly puts an element with a name of its own beside the field, and others put a plain one under the body.
    run_as_extension(
        &demo,
        None,
        "(() => {
          const host = document.createElement('grammarly-extension');
          host.id = 'probe-extension-host';
          host.textContent = 'G';
          document.querySelector('[data-testid=\"task-description\"]').insertAdjacentElement('afterend', host);
          const widget = document.createElement('div');
          widget.id = 'probe-extension-widget';
          widget.textContent = 'widget';
          document.body.appendChild(widget);
        })()",
    );
    for id in ["#probe-extension-host", "#probe-extension-widget"] {
        let node = demo.page.locator(id);
        expect(&node).to_have_attribute("data-demo-foreign", "");
        expect(&node).to_be_hidden();
    }
    // The page's own nodes in the same two places stay, also one with a name that nobody defined.
    demo.page.evaluate(
        "() => {
          const own = document.createElement('x-page-own');
          own.id = 'probe-page-host';
          own.textContent = 'own';
          document.querySelector('[data-testid=\"task-description\"]')?.insertAdjacentElement('afterend', own);
          const widget = document.createElement('div');
          widget.id = 'probe-page-widget';
          widget.textContent = 'own';
          document.body.appendChild(widget);
        }",
    );
    for id in ["#probe-page-host", "#probe-page-widget"] {
        let node = demo.page.locator(id);
        expect(&node).to_be_visible();
        expect(&node)
            .not()
            .to_have_attribute("data-demo-foreign", "");
    }
    expect_no_errors();
}

fn node_in_the_guest() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "browser"), ("embed", "1"), ("still", "1")]);
    let guest = demo
        .page
        .frame_locator("[data-testid=\"browser-webview\"] iframe");
    // It is marked as soon as the guest has loaded and is looked after.
    expect(&guest.locator("html")).to_have_attribute("translate", "no");
    run_as_extension(
        &demo,
        Some("/guest/"),
        "(() => {
          const widget = document.createElement('div');
          widget.id = 'probe-guest-widget';
          widget.textContent = 'widget';
          document.body.appendChild(widget);
        })()",
    );
    let node = guest.locator("#probe-guest-widget");
    expect(&node).to_have_attribute("data-demo-foreign", "");
    expect(&node).to_be_hidden();
    expect_no_errors();
}

/// The guest is read through its element, because it has the page's own address. A guest that is being loaded has no layer.
const LAYER: &str = "() => {
  const guest = [...document.querySelectorAll('iframe')].map((frame) => frame.contentWindow)
    .find((window) => window?.location.href.includes('contoso-web'));
  if (!guest) return 'no guest';
  if (guest.__guestStamp) return 'still the first document';
  const host = guest.document.querySelector('[data-kangentic-annotations]');
  if (!host) return 'no layer';
  return host.hasAttribute('data-demo-foreign') ? 'the layer was swept away' : 'drawn';
}";

fn scripts_in_the_guest() {
    let demo = Demo::open();
    demo.goto_ready(&[("view", "browser-annotations"), ("embed", "1")]);
    poll(|| demo.page.evaluate(LAYER)).to_be("drawn");
    // The stamp goes away with the document, so a reload can be seen.
    let guest = demo.page.frame_locator("iframe[src*=\"contoso-web\"]");
    guest
        .locator("html")
        .evaluate("() => { window.__guestStamp = true; }");
    assert_eq!(demo.page.evaluate(LAYER), "still the first document");

    // The last call never settles, so only the reload can answer it. A timer ends the wait when it does not.
    let answers = demo.page.evaluate(
        "async () => {
          const host = document.querySelector('[data-testid=\"browser-webview\"]');
          const webview = host?.tagName === 'WEBVIEW' ? host : host?.querySelector('webview');
          if (!webview) throw new Error('there is no webview');
          const sum = await webview.executeJavaScript('1 + 1');
          const awaited = await webview.executeJavaScript('Promise.resolve(5)');
          const thrown = await webview.executeJavaScript('throw new Error(\"boom\")').then(() => null, (error) => error.message);
          const never = webview.executeJavaScript('new Promise(function () {})');
          webview.reload();
          const afterReload = await Promise.race([
            never.then((value) => (value === undefined ? 'nothing' : 'something')),
            new Promise((resolve) => setTimeout(() => resolve('it never settled'), 3000)),
          ]);
          return { sum, awaited, thrown, afterReload };
        }",
    );
    let wanted = json!({ "sum": 2, "awaited": 5, "thrown": "boom", "afterReload": "nothing" });
    assert_eq!(answers, wanted);
    poll(|| demo.page.evaluate(LAYER)).to_be("drawn");
    expect_no_errors();
}
