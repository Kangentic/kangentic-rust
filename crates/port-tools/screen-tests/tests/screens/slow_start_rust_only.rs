//! A slow shell can take minutes to run the line that starts the agent. The core says so in a push that changes nothing else of the session,
//! which the desktop app does since 0.74.0. Without this a card and its window show the model of the column at 0%, as if an agent ran there
//! and had nothing to do.
use serde_json::{Value, json};

use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::monitor_writes::{Task, launch, open_monitor, session_id_of};
use crate::one_agent::{OneAgent, SESSION, TASK, context_bar, update_usage, usage};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a slow start reads as starting in the card and the task window, then gives way to the model",
        card_and_window,
    ),
    (
        "a bar whose model came during a slow start folds like any other",
        bar_folds_afterwards,
    ),
    (
        "a slow start reads as starting on the card of the monitor",
        monitor_card,
    ),
]);

const STARTING: &str = "Starting agent...";
const MODEL: &str = "Opus 4.8";

/// Changes the session as a push of the core does, and nothing else of it. A null takes the value away.
#[track_caller]
fn push_session(page: &Page, changes: &Value) {
    page.evaluate_with(
        "([id, changes]) => {
          const session = window.__zustandStores.session.getState().sessions.find((one) => one.id === id);
          const fields = Object.fromEntries(Object.entries(changes).map(([name, value]) => [name, value ?? undefined]));
          window.__mockFireStatus(id, { ...session, ...fields });
        }",
        json!([SESSION, changes]),
    );
}

fn model() -> Value {
    usage(&json!({ "id": "claude-opus-4-8", "displayName": MODEL }))
}

fn card_and_window() {
    let page = OneAgent {
        // An exited agent has no bar in To Do.
        lane: Some("Planning"),
        activity: Some("idle"),
        ..OneAgent::default()
    }
    .launch();
    update_usage(&page, &model());
    let card = page.locator(&format!(r#"[data-swimlane-name] [data-task-id="{TASK}"]"#));
    let on_card = card.get_by_test_id("usage-bar");
    let in_window = page.locator(r#"#window-layer-root [data-testid="usage-bar"]"#);
    let both = [&on_card, &in_window];
    expect(&on_card).to_contain_text(MODEL);

    push_session(&page, &json!({ "startSlow": true }));
    expect(&on_card).to_have_text(STARTING);
    card.click();
    expect(&in_window).to_have_text(STARTING);
    push_session(&page, &json!({ "startSlow": null }));
    for bar in both {
        expect(bar).to_contain_text(MODEL);
    }

    push_session(&page, &json!({ "startSlow": true, "resuming": true }));
    for bar in both {
        expect(bar).to_have_text("Resuming agent...");
    }

    // The push of an end leaves the mark where it is.
    push_session(
        &page,
        &json!({ "resuming": false, "status": "exited", "exitCode": 0 }),
    );
    expect(&in_window).to_contain_text(MODEL);
}

/// The row of the bar is drawn for the first time once the start is over, and has to be measured from there.
fn bar_folds_afterwards() {
    let page = OneAgent::default().launch();
    let bar = context_bar(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    push_session(&page, &json!({ "startSlow": true }));
    let mut told = model();
    told["toolCallCount"] = json!(42);
    update_usage(&page, &told);
    expect(&bar).that_stays().to_have_text(STARTING);

    push_session(&page, &json!({ "startSlow": null }));
    expect(&bar).to_contain_text(MODEL);
    let folded = |bar: &Locator| bar.locator(r#"[data-fold-id="shell"][data-folded]"#);
    expect(&folded(&bar)).to_have_count(0);
    page.set_viewport_size(700, 700);
    expect(&folded(&bar)).to_have_count(1);
    expect(&bar.get_by_test_id("context-bar-overflow")).to_be_visible();
}

fn monitor_card() {
    let task = Task {
        id: "slow",
        display_id: 1,
        title: "Slow to start",
        lane: "Planning",
        session: true,
        ..Task::default()
    };
    let session = session_id_of(task.id);
    let page = launch(&[task], false, "");
    open_monitor(&page);
    let footer = page
        .get_by_test_id("monitor-page")
        .locator(&format!(r#"[data-session-id="{session}"]"#))
        .get_by_test_id("monitor-card-usage");
    let push = |is_slow: bool| {
        page.evaluate_with(
            "(startSlow) => window.__mockFireMonitorChanged(window.__mockMonitorRows.map((row) => ({ ...row, modelReported: true, startSlow })))",
            is_slow,
        );
    };
    push(false);
    expect(&footer).to_contain_text("Opus 5");
    push(true);
    expect(&footer).to_have_text(STARTING);
    push(false);
    expect(&footer).to_contain_text("Opus 5");
}
