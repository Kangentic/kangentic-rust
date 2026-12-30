//! A frame draws no focus outline for its own clicks until a visitor presses something.
//!
//! The scene opens its prompt with clicks that a script makes, and the prompt puts the focus on its button. The browser counts only real
//! input, so it would draw an outline there, where it draws none after a real click.
use std::time::Duration;

use serde_json::json;

use crate::expect::{expect, poll};
use crate::frame::Demo;
use crate::locator::Find;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a frame draws no focus outline for its own clicks, and a visitor's first key brings it back",
        first_key,
    ),
    (
        "a synthesized pointer or key does not lift the focus outline suppression, a real mouse press does",
        only_real_input,
    ),
])
.lasting(Duration::from_secs(30));

/// A field and a button with the same outline, each focused by a script. A field keeps its outline, as it does after a real click.
const OUTLINES: &str = "() => {
  if (!document.getElementById('outline-probe-field')) {
    const style = document.createElement('style');
    style.textContent = '#outline-probe-field:focus-visible, #outline-probe-button:focus-visible { outline: 2px solid rgb(255, 0, 0); }';
    document.head.appendChild(style);
    const field = document.createElement('input');
    field.id = 'outline-probe-field';
    const button = document.createElement('button');
    button.id = 'outline-probe-button';
    button.textContent = 'probe';
    document.body.append(field, button);
  }
  return ['outline-probe-field', 'outline-probe-button'].map((id) => {
    const element = document.getElementById(id);
    element.focus({ preventScroll: true });
    return getComputedStyle(element).outlineStyle;
  });
}";

fn prompt() -> Demo {
    let demo = Demo::open();
    demo.goto_ready(&[
        ("view", "settings-language"),
        ("embed", "1"),
        ("still", "1"),
    ]);
    demo
}

fn first_key() {
    let demo = prompt();
    let focus = demo.page.evaluate(
        "() => {
          const active = document.activeElement;
          return {
            inPrompt: Boolean(active?.closest('[data-testid=\"language-restart-confirm\"]')),
            focusVisible: Boolean(active?.matches(':focus-visible')),
            outline: active ? getComputedStyle(active).outlineStyle : '',
          };
        }",
    );
    let hidden = json!({ "inPrompt": true, "focusVisible": true, "outline": "none" });
    assert_eq!(focus, hidden);
    assert_eq!(demo.page.evaluate(OUTLINES), json!(["solid", "none"]));
    demo.page.press("Shift");
    poll(|| demo.page.evaluate(OUTLINES)).to_be(json!(["solid", "solid"]));
}

/// The mark is read here and no outline: after a real press the browser draws none for a focus by script, with the mark or without it.
fn only_real_input() {
    let demo = prompt();
    expect(&demo.root()).to_have_attribute("data-demo-untouched", "");
    // The listeners run at once, so the answer is there in the same function.
    let is_untouched = demo.page.evaluate(
        "() => {
          document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, composed: true }));
          document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift', bubbles: true, composed: true }));
          return document.documentElement.hasAttribute('data-demo-untouched');
        }",
    );
    assert_eq!(is_untouched, true);
    // The heading of the prompt is no control, and not what lies behind the prompt either.
    let heading = demo.page.get_by_test_id("language-restart-confirm");
    let heading = heading.locator("h3").bounding_box();
    demo.page.mouse_click(
        heading.x + heading.width / 2.0,
        heading.y + heading.height / 2.0,
    );
    expect(&demo.root())
        .not()
        .to_have_some_attribute("data-demo-untouched");
}
