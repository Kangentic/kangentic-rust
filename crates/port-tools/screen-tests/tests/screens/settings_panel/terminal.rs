//! The size and the family of the letters in the terminals. Both save while somebody types.
use serde_json::Value;

use super::{close_settings, header, saved_for_all, saved_for_project, settings_on};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;

/// The family that is saved from the start.
const FAMILIES: &str = r#"Menlo, Consolas, "Courier New", monospace"#;
/// Keeps each size that is saved from now on.
const RECORD_SIZES: &str = "() => {
  const config = window.electronAPI.config;
  const save = config.set;
  window.__fontSizeWrites = [];
  config.set = (partial) => {
    const size = partial?.terminal?.fontSize;
    if (typeof size === 'number') window.__fontSizeWrites.push(size);
    return save(partial);
  };
}";
/// Holds back what is saved from now on, until the test calls `__releaseWrites`.
const HOLD_WRITES: &str = "() => {
  const config = window.electronAPI.config;
  const save = config.set;
  const held = [];
  config.set = (partial) => new Promise((resolve, reject) => {
    held.push(() => save(partial).then(resolve, reject));
  });
  window.__releaseWrites = async () => {
    config.set = save;
    for (const release of held) await release();
  };
}";

fn size_field(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-terminal.fontSize")
        .locator("input")
}

#[track_caller]
fn expect_saved_size(page: &Page, size: i64) {
    poll(|| saved_for_all(page)["terminal"]["fontSize"].take())
        .timeout(3_000)
        .to_be(size);
}

#[track_caller]
fn sizes_written(page: &Page) -> Vec<i64> {
    page.read("() => window.__fontSizeWrites", Value::Null)
}

/// Types key by key over what the field has.
#[track_caller]
fn type_over(field: &Locator, text: &str) {
    field.press("ControlOrMeta+a");
    field.press_sequentially(text);
}

/// Puts a size into the field at once and leaves it.
#[track_caller]
fn save_size(page: &Page, size: i64) {
    let field = size_field(page);
    field.fill(&size.to_string());
    field.blur();
    expect_saved_size(page, size);
}

pub fn size_is_global() {
    let page = settings_on("Terminal");
    save_size(&page, 22);
    let own = saved_for_project(&page);
    assert!(
        own["terminal"].get("fontSize").is_none(),
        "the project has it too: {own}"
    );
    save_size(&page, 14);
    close_settings(&page);
}

/// The way to 100 goes over 10, which is in the range from 8 to 32. A size outside of it would crash the drawing of the terminals.
pub fn size_above_the_range() {
    let page = settings_on("Terminal");
    page.evaluate(RECORD_SIZES);
    let field = size_field(&page);
    expect(&field).to_have_value("14");

    field.click();
    type_over(&field, "40");
    expect(&field).to_have_value("40");
    field.blur();
    expect(&field).to_have_value("14");
    let written = sizes_written(&page);
    assert!(written.is_empty(), "it saved {written:?}");
    assert_eq!(saved_for_all(&page)["terminal"]["fontSize"], 14);

    field.click();
    type_over(&field, "100");
    expect(&field).to_have_value("100");
    field.blur();
    expect_saved_size(&page, 10);
    let written = sizes_written(&page);
    assert_eq!(written, [10]);
    assert!(written.iter().all(|size| *size <= 32));
    assert!(written.iter().all(|size| *size >= 8));
    // What was refused goes with the focus.
    expect(&field).to_have_value("10");

    save_size(&page, 14);
    close_settings(&page);
}

/// A size that is refused says so, and it does not hide one that another window or an agent has saved.
pub fn size_from_outside() {
    let page = settings_on("Terminal");
    let field = size_field(&page);
    expect(&field).to_have_value("14");
    expect(&field).to_have_attribute("aria-invalid", "false");

    let border = || field.evaluate("(element) => getComputedStyle(element).borderTopColor");
    field.click();
    let border_with_focus = border();
    type_over(&field, "5");
    expect(&field).to_have_value("5");
    expect(&field).to_have_attribute("aria-invalid", "true");
    // The color of the warning wins over that of the focus.
    poll(border).until(|color| *color != border_with_focus);
    let range = page.get_by_test_id("terminal-font-size-range");
    expect(&range).to_have_text("Use 8 to 32.");
    let id = range.get_attribute("id").unwrap_or_default();
    expect(&field).to_have_attribute("aria-describedby", id);

    page.evaluate(
        "async () => {
          await window.__zustandStores.config.getState().updateConfig({ terminal: { fontSize: 18 } });
        }",
    );
    expect(&field).to_be_focused();
    expect(&field).to_have_value("18");
    expect(&field).to_have_attribute("aria-invalid", "false");
    expect(&range).to_have_count(0);

    type_over(&field, "16");
    expect_saved_size(&page, 16);
    expect(&field).to_have_value("16");

    save_size(&page, 14);
    close_settings(&page);
}

fn family_field(page: &Page) -> Locator {
    page.get_by_test_id("setting-row-terminal.fontFamily")
        .get_by_test_id("terminal-font-family")
}

fn font(page: &Page, name: &str) -> Locator {
    page.get_by_test_id(&format!("terminal-font-family-option-{name}"))
}

#[track_caller]
fn expect_saved_family(page: &Page, family: &str) {
    poll(|| saved_for_all(page)["terminal"]["fontFamily"].take())
        .timeout(3_000)
        .to_be(family);
}

/// A font that was not found on the computer can be typed all the same. The mock has a fixed list of six.
pub fn family_listed_and_typed() {
    let page = settings_on("Terminal");
    let field = family_field(&page);
    field.click();
    expect(&font(&page, "Consolas")).to_be_visible();
    font(&page, "Consolas").click();
    expect(&field).to_have_value("Consolas");
    expect_saved_family(&page, "Consolas");
    for typed in ["Custom Handwritten Font", FAMILIES] {
        field.fill(typed);
        expect_saved_family(&page, typed);
    }
    close_settings(&page);
}

/// A field that was cleared stays empty while the change is still on its way. The saved font must not come back into it.
pub fn family_cleared() {
    let page = settings_on("Terminal");
    let field = family_field(&page);
    field.click();
    font(&page, "Consolas").click();
    expect_saved_family(&page, "Consolas");

    page.evaluate(HOLD_WRITES);
    field.click();
    field.select_text();
    field.press("Backspace");
    // One look each, because the wrong text would be right a moment later.
    assert_eq!(field.input_value(), "");
    assert_eq!(saved_for_all(&page)["terminal"]["fontFamily"], "Consolas");

    page.evaluate("() => window.__releaseWrites()");
    expect_saved_family(&page, "");
    assert_eq!(field.input_value(), "");

    field.fill(FAMILIES);
    expect_saved_family(&page, FAMILIES);
    close_settings(&page);
}

pub fn family_filters() {
    let page = settings_on("Terminal");
    let field = family_field(&page);
    field.click();
    field.fill("Con");
    expect(&font(&page, "Consolas")).to_be_visible();
    for other in [
        "Cascadia Code",
        "Courier New",
        "Fira Code",
        "JetBrains Mono",
        "Menlo",
    ] {
        expect(&font(&page, other)).to_have_count(0);
    }
    field.fill("zzzznomatch");
    expect(&page.get_by_text(r#"No fonts match "zzzznomatch""#)).to_be_visible();
    field.fill(FAMILIES);
    expect_saved_family(&page, FAMILIES);
    close_settings(&page);
}

pub fn family_click_outside() {
    let page = settings_on("Terminal");
    family_field(&page).click();
    expect(&font(&page, "Consolas")).to_be_visible();
    header(&page).click();
    expect(&font(&page, "Consolas")).to_have_count(0);
    close_settings(&page);
}

pub fn family_by_keyboard() {
    let page = settings_on("Terminal");
    let field = family_field(&page);
    let first = font(&page, "Cascadia Code");
    field.click();
    expect(&first).to_be_visible();
    field.press("ArrowDown");
    expect(&first).to_be_focused();
    first.press("Escape");
    expect(&first).to_have_count(0);
    close_settings(&page);
}
