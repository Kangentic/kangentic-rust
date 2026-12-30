//! What closes over the page goes away even when the browser never says that its closing animation has ended.
//!
//! The browser leaves that out now and then, and in a hidden window it waits with it. The overlay then stayed for good, and no key and no
//! click could close it. Here nothing that closes is animated, so the browser never says it.
use serde_json::Value;

use crate::app::{create_project, launch_page, run_id, wait_for_board};
use crate::board::create_task;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Overlay exit fallback (animationend never fires) > New Task dialog (BaseDialog, dialog variant) still closes on Escape",
        new_task_dialog,
    ),
    (
        "Overlay exit fallback (animationend never fires) > Settings panel (SettingsPanelShell, panel variant) still closes on Escape",
        settings_panel,
    ),
    (
        "Overlay exit fallback (animationend never fires) > Task-detail window (WindowFrame, dialog variant) still closes on Escape",
        task_window,
    ),
    (
        "Overlay exit fallback (animationend never fires) > an overlay stays at least as long as the longest closing animation",
        stays_for_the_animation,
    ),
    (
        "Overlay exit fallback (animationend never fires) > a popover opened again while it closes stays, also after the time of the first close",
        opened_again,
    ),
]);

const NO_CLOSING_ANIMATION: &str = ".overlay-content-out, .overlay-backdrop-out, .overlay-panel-out, \
    .overlay-popover-out, .overlay-command-bar-out { animation: none !important; }";

/// Writes down in `__closingTook` how long the dialog is still there after it began to close.
const TIME_THE_CLOSE: &str = r#"() => {
  window.__closingTook = null;
  let closingSince = null;
  const observer = new MutationObserver(() => {
    const dialog = document.querySelector('[data-testid="new-task-dialog"]');
    if (closingSince === null && document.querySelector('.overlay-content-out')) closingSince = performance.now();
    if (closingSince !== null && !dialog) {
      window.__closingTook = performance.now() - closingSince;
      observer.disconnect();
    }
  });
  observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['class'] });
}"#;

/// The longest of the times that the styles give to a closing animation, in milliseconds.
const LONGEST_ANIMATION: &str = "() => {
  const style = getComputedStyle(document.documentElement);
  const times = ['overlay', 'popover', 'panel', 'command-bar'].map((kind) => {
    const written = style.getPropertyValue(`--${kind}-exit-duration`).trim();
    return parseFloat(written) * (written.endsWith('ms') ? 1 : 1000);
  });
  return Math.max(...times);
}";

/// All of it is in the page, because the second click has to come while the menu still closes. It looks for three times as long as an overlay
/// without its animation stays.
const OPEN_CLOSE_OPEN: &str = r#"async () => {
  const frame = () => new Promise((resolve) => { requestAnimationFrame(() => resolve()); });
  const until = async (isTrue) => {
    const deadline = performance.now() + 5000;
    while (!isTrue()) {
      if (performance.now() > deadline) return false;
      await frame();
    }
    return true;
  };
  const button = document.querySelector('[data-testid="board-filter-btn"]');
  const isClosing = () => document.querySelector('.overlay-popover-out') !== null;
  const isOpen = () => document.querySelector('[data-testid="filter-priority"]') !== null && !isClosing();
  button?.click();
  if (!await until(isOpen)) return 'did not open';
  button?.click();
  if (!await until(isClosing)) return 'did not start to close';
  button?.click();
  if (!await until(isOpen)) return 'did not open again';
  const watchedUntil = performance.now() + 900;
  while (performance.now() < watchedUntil) {
    if (!isOpen()) return 'went away again';
    await frame();
  }
  return 'stayed';
}"#;

#[track_caller]
fn launch_without_closing_animations() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Overlay Exit Fallback Test {}", run_id()));
    page.add_style_tag(NO_CLOSING_ANIMATION);
    page
}

#[track_caller]
fn click_add_task(page: &Page) {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
}

fn new_task_dialog() {
    let page = launch_without_closing_animations();
    click_add_task(&page);
    let dialog = page.get_by_test_id("new-task-dialog");
    expect(&dialog).to_be_visible();

    page.press("Escape");
    // It takes 300 ms. The rest is for a slow computer.
    expect(&dialog).timeout(5_000).to_have_count(0);
}

fn settings_panel() {
    let page = launch_without_closing_animations();
    page.locator(r#"[data-testid="settings-button"]"#).click();
    let panel = page.get_by_test_id("settings-panel");
    expect(&panel).to_be_visible();

    page.press("Escape");
    expect(&panel).timeout(5_000).to_have_count(0);
}

fn task_window() {
    let page = launch_without_closing_animations();
    let title = format!("Overlay Fallback Task {}", run_id());
    create_task(&page, &title, "");
    page.locator(r#"[data-testid="swimlane"]"#)
        .locator(&format!("text={title}"))
        .first()
        .click();
    let window = page.get_by_test_id("task-detail-dialog");
    expect(&window).to_be_visible();

    page.press("Escape");
    expect(&window).timeout(5_000).to_have_count(0);
    wait_for_board(&page);
}

/// An overlay that goes too soon would cut the animation off for everybody.
fn stays_for_the_animation() {
    let page = launch_without_closing_animations();
    click_add_task(&page);
    expect(&page.get_by_test_id("new-task-dialog")).to_be_visible();

    page.evaluate(TIME_THE_CLOSE);
    page.press("Escape");
    let closing_took = || page.read::<Option<f64>>("() => window.__closingTook", Value::Null);
    poll(closing_took).timeout(5_000).until(Option::is_some);

    let longest: f64 = page.read(LONGEST_ANIMATION, Value::Null);
    assert!(longest > 0.0);
    assert!(closing_took().is_some_and(|took| took >= longest));
}

fn opened_again() {
    let page = launch_without_closing_animations();
    let outcome = page.evaluate(OPEN_CLOSE_OPEN);
    assert_eq!(outcome, "stayed");
    page.locator(r#"[data-testid="board-filter-btn"]"#).click();
    expect(&page.locator(r#"[data-testid="filter-priority"]"#)).to_have_count(0);
}
