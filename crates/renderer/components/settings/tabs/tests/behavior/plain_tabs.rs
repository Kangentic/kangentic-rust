//! `browser-settings.spec.ts`, `developer-tab-defaults.spec.ts`, `link-click-setting.spec.ts`, and the Move button of
//! `project-move.spec.ts`.

use serde_json::{Value, json};

use super::driver::TabPage;
use super::{open_project, saved, saved_in_alpha, with};

const URL_FIELD: &str = "placeholder=http://localhost:5173";
const SWITCH: &str = "setting-row-browser.enabled";

fn browser(overrides: Value, answers: Value) -> TabPage {
    let state = with(open_project(), json!({ "overrides": overrides }));
    TabPage::open("browser", state, answers)
}

#[test]
fn clearing_the_browser_asks_first_and_cancel_does_nothing() {
    let mut page = browser(Value::Null, json!({}));
    assert_eq!(page.get("browser-clear-storage").text, "Clear data");
    page.click("browser-clear-storage");
    assert!(
        page.elements()
            .iter()
            .any(|element| element.text == "Clear browser data?")
    );
    assert!(
        !page
            .elements()
            .iter()
            .any(|element| element.text == "Don't ask again")
    );
    // The button cannot be pressed twice while the question stands.
    assert!(page.get("browser-clear-storage").is_disabled());
    page.click("text:Cancel");
    assert!(
        !page
            .elements()
            .iter()
            .any(|element| element.text == "Clear browser data?")
    );
    assert!(!page.get("browser-clear-storage").is_disabled());
    assert!(page.asked().is_empty());
    assert!(page.toasts().is_empty());
}

#[test]
fn clearing_the_browser_says_how_it_went() {
    let cleared = json!([
        "success",
        "Browser data cleared",
        "Reload the Kangentic browser to apply."
    ]);
    let failed = json!([
        "error",
        "Couldn't clear browser data",
        "Simulated electron failure."
    ]);
    for (answer, toast) in [
        (json!({ "ok": null }), cleared),
        (json!({ "error": "simulated electron failure" }), failed),
    ] {
        let mut page = browser(Value::Null, json!({ "browser.clearStorage": answer }));
        page.click("browser-clear-storage");
        // The first is the button of the card.
        page.click("text:Clear data@1");
        assert_eq!(page.asked(), [json!(["browser.clearStorage", []])]);
        assert_eq!(page.toasts(), [toast]);
        assert_eq!(page.get("browser-clear-storage").text, "Clear data");
        assert!(!page.get("browser-clear-storage").is_disabled());
    }
}

#[test]
fn the_button_waits_while_the_browser_is_cleared() {
    let mut page = browser(Value::Null, json!({}));
    page.click("browser-clear-storage");
    page.click("text:Clear data@1");
    assert_eq!(page.get("browser-clear-storage").text, "Clearing...");
    assert!(page.get("browser-clear-storage").is_disabled());
}

#[test]
fn switching_the_browser_off_hides_its_address_and_keeps_the_rest() {
    let mut page = browser(Value::Null, json!({}));
    assert!(page.is_checked(SWITCH));
    page.click(SWITCH);
    assert!(!page.is_checked(SWITCH));
    assert!(page.find(URL_FIELD).is_none());
    assert!(!page.get("browser-clear-storage").is_disabled());
    page.click(SWITCH);
    assert!(page.is_checked(SWITCH));
    assert_eq!(
        page.asked(),
        [
            saved_in_alpha(json!({ "browser": { "enabled": false } })),
            saved_in_alpha(json!({ "browser": { "enabled": true } })),
        ]
    );
}

/// An empty text is how the original says that a project has no address of its own.
#[test]
fn the_address_is_saved_without_the_spaces_around_it() {
    let mut page = browser(Value::Null, json!({}));
    page.type_in(URL_FIELD, "  http://localhost:4321 ");
    assert!(page.asked().is_empty());
    page.leave(URL_FIELD);
    page.type_in(URL_FIELD, "");
    page.leave(URL_FIELD);
    assert_eq!(
        page.asked(),
        [
            saved_in_alpha(json!({ "browser": { "defaultUrl": "http://localhost:4321" } })),
            saved_in_alpha(json!({ "browser": { "defaultUrl": "" } })),
        ]
    );
}

#[test]
fn links_open_where_the_choice_says() {
    let mut page = TabPage::open("behavior", json!({}), json!({}));
    let is_chosen = |page: &TabPage, text: &str| page.is_checked(&format!("text:{text}"));
    assert!(is_chosen(&page, "Default browser"));
    page.click("text:Kangentic browser");
    assert!(is_chosen(&page, "Kangentic browser") && !is_chosen(&page, "Default browser"));
    page.click("text:Default browser");
    assert_eq!(
        page.asked(),
        [
            saved(json!({ "linkClickTarget": "kangentic" })),
            saved(json!({ "linkClickTarget": "default" })),
        ]
    );
}

#[test]
fn what_a_development_build_logs_unless_told_otherwise() {
    const LOGS: &str = "setting-row-developer.persistConsoleLogs";
    const TRAFFIC: &str = "setting-row-developer.recordIpcTraffic";
    let never = json!({});
    let refused = json!({ "global": { "developer": { "persistConsoleLogs": false, "recordIpcTraffic": false } } });
    for (state, build, logs, traffic) in [
        (&never, json!({}), false, false),
        (&never, json!({ "isDev": true }), true, false),
        (
            &never,
            json!({ "isDev": true, "isEphemeralPreview": true }),
            true,
            true,
        ),
        (
            &refused,
            json!({ "isDev": true, "isEphemeralPreview": true }),
            false,
            false,
        ),
    ] {
        let page = TabPage::open("developer", with(state.clone(), build), json!({}));
        assert_eq!(
            (page.is_checked(LOGS), page.is_checked(TRAFFIC)),
            (logs, traffic)
        );
    }
}

#[test]
fn moving_a_project_names_the_one_whose_settings_show() {
    let state = with(open_project(), json!({ "settingsPath": super::BETA }));
    let mut page = TabPage::open("general", state, json!({}));
    assert_eq!(page.get("project-location-path").text, super::BETA);
    page.click("project-location-move");
    assert_eq!(page.asked(), [json!(["move", ["two"]])]);
}

/// Every switch of the tabs that only show settings, with the change it asks for.
#[test]
fn each_switch_saves_its_own_setting() {
    let flat = |keys: &[&str]| -> Vec<(String, Vec<String>)> {
        let keys = keys.iter();
        keys.map(|key| {
            (
                (*key).to_owned(),
                key.split('.').map(str::to_owned).collect(),
            )
        })
        .collect()
    };
    for (tab, state, keys) in [
        (
            "board",
            json!({}),
            flat(&[
                "shrinkEmptyColumns",
                "terminalPanelVisible",
                "statusBarVisible",
                "skipBoardConfigConfirm",
            ]),
        ),
        (
            "task",
            json!({}),
            flat(&[
                "showTaskNumbers",
                "showTaskPriority",
                "showTaskLabels",
                "showTaskArtifacts",
                "showTaskIssues",
                "showTaskPullRequests",
                "contextBar.showShell",
                "contextBar.showVersion",
                "contextBar.showElapsed",
                "contextBar.showCost",
                "contextBar.showToolCalls",
                "contextBar.showAgentActive",
                "contextBar.showTokens",
                "contextBar.showContextFraction",
                "contextBar.showProgressBar",
                "contextBar.showRateLimits",
            ]),
        ),
        (
            "changes",
            json!({}),
            flat(&[
                "diffIgnoreWhitespace",
                "diffCollapseUnchanged",
                "diffWrapLines",
                "diffUseInlineWhenNarrow",
                "diffFlatList",
            ]),
        ),
        (
            "behavior",
            json!({}),
            flat(&[
                "autoUpdate",
                "autoFocusIdleSession",
                "agent.autoResumeSessionsOnRestart",
                "stopLeftoverProcesses",
                "restoreWindowPosition",
            ]),
        ),
        (
            "browserAutomation",
            json!({}),
            flat(&[
                "browserAutomation.allowInteraction",
                "browserAutomation.restrictNavigationToLocalhost",
                "browserAutomation.allowNavigation",
                "browserAutomation.allowEval",
                "browserAutomation.enabled",
            ]),
        ),
        (
            "developer",
            json!({}),
            flat(&[
                "developer.activityDebugOverlay",
                "developer.persistConsoleLogs",
                "developer.recordIpcTraffic",
            ]),
        ),
    ] {
        let mut page = TabPage::open(tab, state, json!({}));
        for (id, path) in keys {
            let row = format!("setting-row-{id}");
            let was = page.is_checked(&row);
            page.click(&row);
            let change = path
                .iter()
                .rev()
                .fold(json!(!was), |value, key| json!({ key: value }));
            assert_eq!(page.asked()[0], saved(change), "{id}");
            if let Some(shown) = page.find(&row) {
                assert_eq!(
                    shown.attribute("aria-checked") == Some("true"),
                    !was,
                    "{id}"
                );
            }
        }
    }
}

/// A tab, the setting, and the text and the value of each choice.
type Choices = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// Every choice of these tabs, by the text it shows. The values are those of the originals.
#[test]
fn each_choice_saves_what_it_says() {
    const CHOICES: [Choices; 7] = [
        (
            "board",
            "columnWidth",
            &[
                ("Narrow", "narrow"),
                ("Default", "default"),
                ("Wide", "wide"),
                ("Fill", "fill"),
            ],
        ),
        (
            "task",
            "cardDensity",
            &[
                ("Compact", "compact"),
                ("Default", "default"),
                ("Comfortable", "comfortable"),
            ],
        ),
        (
            "task",
            "cardPreview",
            &[
                ("Latest", "agent-latest-message"),
                ("Recent", "agent-messages"),
                ("Description", "description"),
            ],
        ),
        (
            "changes",
            "diffViewMode",
            &[("Side by side", "split"), ("Inline", "inline")],
        ),
        (
            "changes",
            "diffDefaultScope",
            &[("Working", "working"), ("Branch", "branch")],
        ),
        (
            "changes",
            "diffFileSort",
            &[
                ("Name", "name"),
                ("Status", "status"),
                ("Size", "size"),
                ("Extension", "ext"),
            ],
        ),
        (
            "behavior",
            "windowLightDismiss",
            &[
                ("Off", "off"),
                ("Single", "single"),
                ("Focused", "focused"),
                ("All", "all"),
            ],
        ),
    ];
    for (tab, setting, options) in CHOICES {
        for (text, value) in options {
            // Another one is chosen, so the click is a change.
            let (_, other) = options
                .iter()
                .find(|(_, other)| other != value)
                .expect("two options");
            let mut page = TabPage::open(tab, json!({ "global": { setting: other } }), json!({}));
            page.click(&format!("text:{text}"));
            assert_eq!(
                page.asked(),
                [saved(json!({ setting: value }))],
                "{setting}"
            );
        }
    }
}

#[test]
fn the_settings_follow_a_project_that_was_moved() {
    let state = with(open_project(), json!({ "settingsPath": super::BETA }));
    let mut page = TabPage::open("general", state, json!({}));
    page.inside(|tabs| {
        let mut moved = (*tabs.app.projects.get().projects[1]).clone();
        moved.path = "D:\\two".to_owned();
        let relocated = tabs.main.relocated.borrow().expect("a callback");
        relocated.call(moved.into());
    });
    let configs = page.tabs().app.configs.get();
    assert_eq!(configs.project_settings_path.as_deref(), Some("D:\\two"));
    assert_eq!(
        configs.project_settings_initial_tab.as_deref(),
        Some("general")
    );
}
