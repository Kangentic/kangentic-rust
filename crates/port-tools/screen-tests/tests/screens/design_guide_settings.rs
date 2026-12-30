//! Settings, Artifacts, Design guide: how many changes the owner and the agents made to it, the list of them with Undo, the whole guide
//! as one text, and Reset. Nothing is kept before Save. A change by an agent is told in a notice that opens the card.
use serde_json::{Value, json};

use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Find, pattern};
use crate::one_agent::OneAgent;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "the design guide: count, diff, Undo, hand edit, Reset, and the toast for an agent's change",
    changes_the_guide,
)]);

const REWORDED: &str = "The owner picks from the picture alone.";
const LEARNED: &str = "Put the recommended option first, right after Current.";
const DRAWN_BY_HAND: &str = "Never draw a phone frame.";

/// A rule of the guide in other words, and a new one that is an hour old.
fn two_changes() -> String {
    format!(
        "window.__mockPreConfigure((state) => {{
          const anHourAgo = new Date(Date.now() - 3600000).toISOString();
          state.config.artifacts = {{ designGuideChanges: [
            {{ id: 'purpose', at: null, text: {}, after: null }},
            {{ id: 'added-1', at: anHourAgo, text: {}, after: 'purpose' }},
          ] }};
        }});",
        json!(REWORDED),
        json!(LEARNED)
    )
}

fn changes_the_guide() {
    set_timeout(60_000);
    let page = OneAgent {
        without_session: true,
        after: two_changes(),
        size: Some((1400, 900)),
        ..OneAgent::default()
    }
    .launch();
    let settings = page.get_by_test_id("settings-panel");
    let card = page.get_by_test_id("settings-card-design-guide");
    until_it_passes(12_000, || {
        if !settings.is_visible() {
            page.get_by_test_id("settings-button").click();
        }
        let tab = page.get_by_test_id("settings-tab-artifacts");
        tab.try_click(2_000).expect("the tab takes a click");
        expect(&card).timeout(2_000).to_be_visible();
    });

    let summary = page.get_by_test_id("design-guide-summary");
    let dialog = page.get_by_test_id("design-guide-dialog");
    let rows = page.get_by_test_id("design-guide-change");
    let field = page.get_by_test_id("design-guide-dialog-field");
    let save = page.get_by_test_id("design-guide-dialog-save");
    let open = page.get_by_test_id("design-guide-expand");
    let reset = page.get_by_test_id("design-guide-reset");
    // What the core has kept, field by field.
    let stored = |field: &str| {
        page.evaluate_with(
            "async (field) => {
              const config = await window.electronAPI.config.getGlobal();
              return (config.artifacts?.designGuideChanges ?? []).map((change) => change[field]);
            }",
            field,
        )
    };
    let texts = || stored("text");

    // The card has the number of changes, and when the last one was.
    expect(&summary).to_have_text(pattern(r"^2 changes\s*1 hour ago$", ""));

    // The list is in the order of the guide.
    open.click();
    expect(&rows).to_have_count(2);
    expect(&rows.nth(0)).to_contain_text("- The owner reviews every save");
    expect(&rows.nth(0)).to_contain_text(format!("+ {REWORDED}"));
    expect(&rows.nth(1)).to_contain_text(format!("+ {LEARNED}"));
    expect(&rows.nth(1)).to_contain_text("1 hour ago");

    // Undo takes back one change, and only Save keeps that.
    rows.nth(0).get_by_test_id("design-guide-undo").click();
    expect(&rows).to_have_count(1);
    assert_eq!(texts(), json!([REWORDED, LEARNED]));
    save.click();
    expect(&dialog).to_be_hidden();
    poll(texts).to_be(json!([LEARNED]));
    expect(&summary).to_contain_text("1 change");

    // Words added to the whole text are one more change, and the list has it before it is kept.
    open.click();
    page.get_by_test_id("design-guide-view-text").click();
    expect(&field).to_have_value(pattern("^The owner reviews every save", ""));
    field.click();
    page.press("Control+End");
    page.type_text(&format!("\n\n{DRAWN_BY_HAND}"));
    page.get_by_test_id("design-guide-view-changes").click();
    expect(&rows).to_have_count(2);
    expect(&rows.nth(1)).to_contain_text(format!("+ {DRAWN_BY_HAND}"));
    save.click();
    poll(texts).to_be(json!([LEARNED, DRAWN_BY_HAND]));
    assert_ne!(stored("at")[1], Value::Null);

    // Reset asks first. After it there is no list, only the text.
    reset.click();
    expect(&page.get_by_test_id("design-guide-reset-confirm"))
        .to_contain_text("This removes your 2 changes to it.");
    assert_eq!(texts().as_array().map(Vec::len), Some(2));
    page.get_by_test_id("design-guide-reset-confirm-confirm")
        .click();
    poll(texts).to_be(json!([]));
    expect(&summary).to_have_text("No changes");
    expect(&reset).to_have_count(0);
    open.click();
    expect(&field).to_be_visible();
    expect(&page.get_by_test_id("design-guide-view")).to_have_count(0);
    page.get_by_test_id("design-guide-dialog-cancel").click();
    expect(&dialog).to_be_hidden();

    // The notice about an agent's change has no button. A click on it opens the card.
    page.press("Escape");
    expect(&settings).to_be_hidden();
    page.evaluate_with(
        "(text) => {
          const change = { id: 'added-1', at: new Date().toISOString(), text, after: 'board-size' };
          window.__mockDesignGuideChanged([change], 'Recommended option goes first');
        }",
        LEARNED,
    );
    let toast = page.get_by_test_id("toast");
    let body = toast.get_by_test_id("toast-body");
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Design guide updated");
    expect(&body).to_contain_text("Recommended option goes first");
    // Right now, because a notice goes by itself and takes its button along.
    assert_eq!(toast.get_by_test_id("toast-action").count(), 0);
    body.click();
    expect(&summary).to_have_text(pattern(r"^1 change\s*Just now$", ""));
}
