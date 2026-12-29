//! The Notifications and Artifacts tabs: `notifications-tab.spec.ts`, `settings-artifacts.spec.ts`,
//! `design-guide-settings.spec.ts` and the cases of `settings-panel.spec.ts` about notifications. Focus, the arrow
//! keys and the places of the menus are in the walks.

use serde_json::{Value, json};

use super::config_tabs::{agent, value};
use super::driver::TabPage;
use super::saved;

const MENU: &str = "notify-sound-onAgentIdle";

fn notices(own: Value, answers: Value) -> TabPage {
    TabPage::open(
        "notifications",
        json!({ "global": { "notifications": own } }),
        answers,
    )
}

fn saved_notice(own: Value) -> Value {
    saved(json!({ "notifications": own }))
}

/// The name of the sound the row of an event shows.
fn sound(page: &TabPage) -> String {
    page.get(MENU).text
}

fn picks_a_file(answer: Value) -> TabPage {
    let mut page = notices(
        json!({ "sounds": { "onAgentIdle": "rise" } }),
        json!({ "notifications.pickSound": answer }),
    );
    page.click(MENU);
    page.click("notify-sound-option-custom");
    page
}

const REFUSAL: &str = "notify-sound-refusal-onAgentIdle";

#[test]
fn each_switch_saves_its_own_part() {
    let mut page = notices(json!({}), json!({}));
    page.click("notify-channel-onAgentCrash-toast");
    page.click("notify-channel-onAgentCrash-desktop");
    assert_eq!(
        page.asked(),
        [
            saved_notice(json!({ "toasts": { "onAgentCrash": false } })),
            saved_notice(json!({ "desktop": { "onAgentCrash": false } })),
        ]
    );
}

/// Each row reads its own event: with one event off, the switch of that row alone is off.
#[test]
fn a_row_shows_no_event_but_its_own() {
    let events = [
        "onAgentIdle",
        "onAgentCrash",
        "onPlanComplete",
        "onWorkflowComplete",
        "onWorkflowStalled",
        "onSpawnStalled",
    ];
    for (part, channel) in [("toasts", "toast"), ("desktop", "desktop")] {
        for off in events {
            let mut switches = json!({});
            for event in events {
                switches[event] = json!(event != off);
            }
            let mut own = json!({});
            own[part] = switches;
            let page = notices(own, json!({}));
            let shown =
                events.map(|event| page.is_checked(&format!("notify-channel-{event}-{channel}")));
            assert_eq!(shown, events.map(|event| event != off), "{part} {off}");
        }
    }
}

#[test]
fn a_sound_is_chosen_and_heard_once() {
    let mut page = notices(json!({ "sounds": { "onAgentIdle": "rise" } }), json!({}));
    assert_eq!(sound(&page), "Rise");
    page.click(MENU);
    page.click("notify-sound-option-chime");
    let chosen = saved_notice(json!({ "sounds": { "onAgentIdle": "chime" } }));
    assert_eq!(page.asked(), [chosen, json!(["play", ["chime"]])]);
    assert_eq!(sound(&page), "Chime");
}

#[test]
fn play_is_heard_and_chooses_nothing() {
    let mut page = notices(json!({ "sounds": { "onAgentIdle": "rise" } }), json!({}));
    page.click(MENU);
    page.click("notify-sound-play-tick");
    assert_eq!(page.asked(), [json!(["play", ["tick"]])]);
    assert_eq!(sound(&page), "Rise");
    assert!(page.find("notify-sound-option-chime").is_some());
}

#[test]
fn off_and_system_are_not_heard() {
    for (id, name) in [("off", "Off"), ("system", "System")] {
        let mut page = notices(json!({}), json!({}));
        page.click(MENU);
        page.click(&format!("notify-sound-option-{id}"));
        assert_eq!(
            page.asked(),
            [saved_notice(json!({ "sounds": { "onAgentIdle": id } }))]
        );
        assert_eq!(sound(&page), name);
    }
}

#[test]
fn a_file_is_picked() {
    let page = picks_a_file(json!({ "ok": { "status": "picked", "fileName": "doorbell.wav" } }));
    let picked = json!({ "sounds": { "onAgentIdle": "custom" }, "customSounds": { "onAgentIdle": "doorbell.wav" } });
    assert_eq!(
        page.asked(),
        [
            json!(["notifications.pickSound", ["onAgentIdle"]]),
            saved_notice(picked),
            json!(["notifications.readSound", ["onAgentIdle"]]),
        ]
    );
    assert_eq!(sound(&page), "doorbell.wav");
}

#[test]
fn a_cancelled_pick_changes_nothing() {
    let page = picks_a_file(json!({ "ok": { "status": "cancelled" } }));
    assert_eq!(
        page.asked(),
        [json!(["notifications.pickSound", ["onAgentIdle"]])]
    );
    assert_eq!(sound(&page), "Rise");
    assert!(page.find(REFUSAL).is_none());
}

#[test]
fn a_refused_file_says_why_until_the_next_pick() {
    let mut page =
        picks_a_file(json!({ "ok": { "status": "refused", "reason": "Larger than 2 MB" } }));
    assert_eq!(page.get(REFUSAL).text, "Larger than 2 MB");
    assert_eq!(sound(&page), "Rise");
    page.click(MENU);
    page.click("notify-sound-option-fall");
    assert!(page.find(REFUSAL).is_none());
    assert_eq!(sound(&page), "Fall");
}

#[test]
fn a_pick_that_fails_says_why() {
    let page = picks_a_file(json!({ "error": "The disk is gone" }));
    assert_eq!(page.get(REFUSAL).text, "The disk is gone");
    assert!(page.toasts().is_empty());
}

#[test]
fn a_file_picked_after_the_tab_closed_is_still_saved() {
    let mut page = notices(json!({}), json!({}));
    page.click(MENU);
    page.click("notify-sound-option-custom");
    page.close();
    let picked = json!({ "status": "picked", "fileName": "doorbell.wav" });
    page.inside(|tabs| tabs.main.release("notifications.pickSound", picked));
    let global = page.tabs().main.global.borrow().clone();
    let global = serde_json::to_value(global).expect("the settings");
    assert_eq!(
        global["notifications"]["customSounds"]["onAgentIdle"],
        "doorbell.wav"
    );
}

#[test]
fn a_file_picked_after_the_tab_closed_that_is_not_saved_says_so() {
    for (refusal, body) in [
        (json!({ "error": "The disk is full" }), "The disk is full."),
        (
            json!({ "ok": { "persisted": false } }),
            "Kangentic could not write its settings file.",
        ),
    ] {
        let mut page = notices(json!({}), json!({ "config.set": refusal }));
        page.click(MENU);
        page.click("notify-sound-option-custom");
        page.close();
        let picked = json!({ "status": "picked", "fileName": "doorbell.wav" });
        page.inside(|tabs| tabs.main.release("notifications.pickSound", picked));
        assert_eq!(page.toasts(), [json!(["error", "Setting not saved", body])]);
        assert_eq!(
            page.tabs().app.toasts.get().toasts[0].duration_ms.get(),
            12_000.0
        );
    }
}

/// `lastFailureToastByKeyRef` of the panel they were picked in, and another panel has its own.
#[test]
fn two_files_that_are_not_saved_after_the_tab_closed_say_so_once() {
    let mut page = notices(
        json!({}),
        json!({ "config.set": { "error": "The disk is full" } }),
    );
    for _ in 0..2 {
        page.click(MENU);
        page.click("notify-sound-option-custom");
    }
    page.close();
    for _ in 0..2 {
        let picked = json!({ "status": "picked", "fileName": "doorbell.wav" });
        page.inside(|tabs| tabs.main.release("notifications.pickSound", picked));
    }
    let asked = page.asked();
    let saves = asked.iter().filter(|asked| asked[0] == "config.set");
    assert_eq!(saves.count(), 2, "{asked:?}");
    assert_eq!(page.toasts().len(), 1);
}

#[test]
fn a_sound_needs_a_toast_or_a_desktop_notification() {
    let page = notices(
        json!({ "toasts": { "onAgentIdle": false }, "desktop": { "onAgentIdle": false }, "sounds": { "onAgentIdle": "fall" } }),
        json!({}),
    );
    assert!(page.get(MENU).is_disabled());
    assert_eq!(sound(&page), "Fall");
}

fn designers() -> Value {
    let modes = json!([{ "mode": "plan", "label": "Plan (Read-Only)" }, { "mode": "acceptEdits", "label": "Accept Edits" }]);
    let models = json!({ "effortLevels": ["low", "high"], "supportsModelOverride": true, "models": ["big"] });
    let mut claude = agent("claude", json!({ "displayName": "Claude Code" }));
    let mut codex = agent("codex", json!({ "displayName": "Codex CLI" }));
    for designer in [&mut claude, &mut codex] {
        designer["kangenticMcp"] = json!("per-session");
        designer["permissions"] = modes.clone();
        designer["defaultPermission"] = json!("acceptEdits");
        designer["capabilities"] = models.clone();
    }
    claude["designEffort"] = json!("high");
    codex["permissions"] = json!([{ "mode": "bypassPermissions", "label": "Full Access" }]);
    codex["defaultPermission"] = json!("bypassPermissions");
    json!([claude, codex])
}

fn artifacts(own: Value) -> TabPage {
    TabPage::open(
        "artifacts",
        json!({ "agents": designers(), "global": { "artifacts": own } }),
        json!({}),
    )
}

fn saved_designer(own: Value) -> Value {
    saved(json!({ "artifacts": { "designAgent": own } }))
}

const DESIGNER: &str = "design-agent-setting";

fn pick(page: &mut TabPage, field: &str, option: &str) {
    page.click(&format!("{DESIGNER}-{field}-toggle"));
    page.click(&format!("{DESIGNER}-{field}-option-{option}"));
}

#[test]
fn the_permission_follows_the_agent() {
    let mut page =
        artifacts(json!({ "designAgent": { "agent": "claude", "permissionMode": "plan" } }));
    let permission = format!("{DESIGNER}-permission");
    assert_eq!(value(&page, &permission), "Plan (Read-Only)");
    let effort = page.get(&format!("{DESIGNER}-effort"));
    assert_eq!(effort.attribute("placeholder"), Some("high"));
    pick(&mut page, "permission", "acceptEdits");
    assert_eq!(
        page.asked(),
        [saved_designer(json!({ "permissionMode": "acceptEdits" }))]
    );
    assert_eq!(value(&page, &permission), "Accept Edits");
    pick(&mut page, "agent", "codex");
    let other = json!({ "agent": "codex", "model": null, "effort": null, "permissionMode": null });
    assert_eq!(page.asked(), [saved_designer(other)]);
    assert_eq!(value(&page, &permission), "Full Access");
}

#[test]
fn an_effort_keeps_the_permission() {
    let mut page = artifacts(json!({ "designAgent": { "agent": "claude" } }));
    pick(&mut page, "effort", "low");
    assert_eq!(page.asked(), [saved_designer(json!({ "effort": "low" }))]);
}

#[test]
fn a_stored_agent_is_not_the_agent_of_the_task_while_agents_are_looked_for() {
    let state = json!({ "global": { "artifacts": { "designAgent": { "agent": "claude" } } } });
    let mut page = TabPage::open("artifacts", state, json!({}));
    let placeholder = |page: &TabPage| {
        let field = page.get(&format!("{DESIGNER}-agent"));
        field.attribute("placeholder").map(str::to_owned)
    };
    assert_eq!(placeholder(&page).as_deref(), Some("Checking..."));
    page.inside(|tabs| tabs.fill(&json!({ "agents": designers() })));
    assert_eq!(value(&page, &format!("{DESIGNER}-agent")), "Claude Code");
    assert_eq!(placeholder(&page).as_deref(), Some("Task's agent"));
}

#[test]
fn the_versions_of_a_done_task_can_go() {
    let mut page = artifacts(json!({}));
    page.click("text:Delete");
    assert_eq!(
        page.asked(),
        [saved(json!({ "artifacts": { "onDone": "delete" } }))]
    );
}

const REWORDED: &str = "The owner looks at every save.";
const LEARNED: &str = "Label each option with a letter.";

fn guide() -> TabPage {
    artifacts(json!({ "designGuideChanges": [
        { "id": "purpose", "at": null, "text": REWORDED, "after": null },
        { "id": "added-1", "at": "1970-01-01T00:00:00.000Z", "text": LEARNED, "after": "purpose" },
    ] }))
}

/// The texts of the changes the settings hold.
fn stored(page: &TabPage) -> Vec<Value> {
    let global = serde_json::to_value(&*page.tabs().main.global.borrow()).expect("the settings");
    let changes = global["artifacts"]["designGuideChanges"]
        .as_array()
        .cloned();
    let changes = changes.unwrap_or_default().into_iter();
    changes.map(|change| change["text"].clone()).collect()
}

fn count(page: &TabPage) -> usize {
    let ids = page.elements().into_iter();
    ids.filter(|element| element.attribute("data-testid") == Some("design-guide-change"))
        .count()
}

#[test]
fn undo_waits_for_save_and_takes_back_its_own_change() {
    let mut page = guide();
    assert!(
        page.get("design-guide-summary")
            .text
            .starts_with("2 changes")
    );
    page.click("design-guide-expand");
    assert_eq!(count(&page), 2);
    page.click("design-guide-undo");
    assert_eq!((count(&page), stored(&page).len()), (1, 2));
    page.click("design-guide-dialog-save");
    assert_eq!(stored(&page), [LEARNED]);
    assert!(
        page.get("design-guide-summary")
            .text
            .starts_with("1 change")
    );
}

#[test]
fn an_edit_of_the_text_is_one_more_change() {
    let mut page = guide();
    page.click("design-guide-expand");
    page.click("design-guide-view-text");
    let text = page
        .get("design-guide-dialog-field")
        .attribute("value")
        .unwrap_or_default()
        .to_owned();
    assert!(text.starts_with(REWORDED), "{text:.80}");
    page.type_in(
        "design-guide-dialog-field",
        &format!("{text}\n\nNever draw a phone frame."),
    );
    page.click("design-guide-view-changes");
    assert_eq!((count(&page), stored(&page).len()), (3, 2));
    page.click("design-guide-dialog-save");
    assert_eq!(
        stored(&page),
        [REWORDED, LEARNED, "Never draw a phone frame."]
    );
}

#[test]
fn a_reset_asks_first() {
    let mut page = guide();
    page.click("design-guide-reset");
    let question = page.elements().into_iter();
    let mut asks =
        question.filter(|element| element.text.contains("This removes your 2 changes to it."));
    assert!(asks.next().is_some());
    assert_eq!(stored(&page).len(), 2);
    page.click("design-guide-reset-confirm-confirm");
    assert_eq!(stored(&page), Vec::<Value>::new());
    assert_eq!(page.get("design-guide-summary").text, "No changes");
    assert!(page.find("design-guide-reset").is_none());
    page.click("design-guide-expand");
    assert!(page.find("design-guide-dialog-field").is_some());
    assert!(page.find("design-guide-view").is_none());
}

#[test]
fn the_number_of_toasts_and_their_seconds_are_saved() {
    let mut page = notices(
        json!({ "toasts": { "maxCount": 5, "durationSeconds": 4 } }),
        json!({}),
    );
    page.click("notify-toast-max-count-increment");
    page.click("notify-toast-duration-decrement");
    assert_eq!(
        page.asked(),
        [
            saved_notice(json!({ "toasts": { "maxCount": 6 } })),
            saved_notice(json!({ "toasts": { "durationSeconds": 3 } })),
        ]
    );
}

#[test]
fn a_change_written_twice_by_hand_shows_twice() {
    let change = |text: &str| json!({ "id": "added-1", "at": null, "text": text, "after": null });
    let mut page = artifacts(json!({ "designGuideChanges": [change(REWORDED), change(LEARNED)] }));
    page.click("design-guide-expand");
    assert_eq!(count(&page), 2);
}
