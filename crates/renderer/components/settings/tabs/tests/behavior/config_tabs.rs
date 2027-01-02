//! `stop-script-setting.spec.ts`, `git-hold-prompt-setting.spec.ts`, the lists of `setting-text-input-commit.spec.ts`,
//! `display-language.spec.ts`, `mcp-connection-row.spec.ts`, `settings-idle-browsers.spec.ts`,
//! `settings-pausing-agents.spec.ts`, `settings-stay-awake.spec.ts`, and the two specs of the Workflow agent.

use serde_json::{Value, json};

use super::driver::TabPage;
use super::{ALPHA, BETA, open_project, saved, saved_in_alpha, with};

const STOP_SCRIPT: &str = "aria-label=Stop script";
const INIT_SCRIPT: &str = "aria-label=Worktree init script";
const HOLD: &str = "setting-row-git.holdPromptForInitScript";
const PROMPT: &str = "workflow-agent-prompt";

pub fn agent(name: &str, more: Value) -> Value {
    let agent = json!({
        "name": name, "displayName": format!("The {name}"), "found": true, "path": name, "version": "1.0.0",
        "permissions": [], "defaultPermission": "acceptEdits",
    });
    with(agent, more)
}

/// The settings a project is answered with.
fn project_config(stop_script: Value) -> Value {
    let config = kangentic_shared_types::AppConfig::default();
    let mut config = serde_json::to_value(config).expect("settings");
    config["git"]["stopScript"] = stop_script;
    json!({ "ok": config })
}

fn git(answers: Value) -> TabPage {
    TabPage::open("git", open_project(), answers)
}

pub fn value(page: &TabPage, name: &str) -> String {
    page.get(name)
        .attribute("value")
        .unwrap_or_default()
        .to_owned()
}

pub fn answer(page: &mut TabPage, answers: Value) {
    let answers = serde_json::from_value(answers).expect("answers");
    page.inside(|tabs| tabs.main.answers.replace(answers));
}

#[test]
fn the_stop_script_is_read_and_saved_for_the_project_whose_settings_show() {
    let state = with(open_project(), json!({ "settingsPath": BETA }));
    let answers = json!({ "config.get": project_config(json!(null)), "boardConfig.setStopScript": { "ok": null } });
    let mut page = TabPage::open("git", state, answers);
    assert_eq!(page.asked(), [json!(["config.get", ["two"]])]);
    assert_eq!(value(&page, STOP_SCRIPT), "");
    assert_eq!(
        page.get(STOP_SCRIPT).attribute("placeholder"),
        Some("npm run stop")
    );
    page.type_in(STOP_SCRIPT, "docker compose down");
    assert!(page.asked().is_empty());
    page.leave(STOP_SCRIPT);
    assert_eq!(
        page.asked(),
        [
            json!(["boardConfig.setStopScript", ["two", "docker compose down"]]),
            json!(["config.get", ["two"]]),
        ]
    );
}

#[test]
fn a_cleared_stop_script_is_saved_as_none() {
    let mut page = git(json!({
        "config.get": project_config(json!("npm run stop")), "boardConfig.setStopScript": { "ok": null },
    }));
    page.asked();
    assert_eq!(value(&page, STOP_SCRIPT), "npm run stop");
    page.type_in(STOP_SCRIPT, "");
    page.leave(STOP_SCRIPT);
    assert_eq!(
        page.asked()[0],
        json!(["boardConfig.setStopScript", ["one", null]])
    );
}

#[test]
fn the_stop_script_cannot_be_edited_until_it_is_read() {
    let page = git(json!({}));
    assert!(page.get(STOP_SCRIPT).is_disabled());
    let page = git(json!({ "config.get": project_config(json!("stop")) }));
    assert!(!page.get(STOP_SCRIPT).is_disabled());
    let page = git(json!({ "config.get": { "error": "The folder is gone" } }));
    assert!(page.get(STOP_SCRIPT).is_disabled());
    assert!(page.toasts().is_empty());
}

#[test]
fn a_stop_script_that_is_not_saved_says_so() {
    let mut page = git(json!({
        "config.get": project_config(json!(null)), "boardConfig.setStopScript": { "error": "the file is locked" },
    }));
    page.type_in(STOP_SCRIPT, "stop");
    page.leave(STOP_SCRIPT);
    assert_eq!(
        page.toasts(),
        [json!([
            "error",
            "Couldn't save Stop script",
            "The file is locked."
        ])]
    );
}

#[test]
fn a_base_branch_that_is_not_saved_says_so() {
    let mut page = git(json!({
        "git.listBranches": { "ok": [{ "name": "develop", "local": false }] },
        "boardConfig.setDefaultBaseBranch": { "error": "the file is locked" },
    }));
    page.click("branch-picker-input");
    page.asked();
    page.click("text:develop");
    assert!(
        page.asked()
            .contains(&json!(["boardConfig.setDefaultBaseBranch", ["develop"]]))
    );
    assert_eq!(
        page.toasts(),
        [json!([
            "error",
            "Couldn't save base branch",
            "The file is locked."
        ])]
    );
}

#[test]
fn the_stop_script_shows_with_worktrees_off() {
    let mut page = git(json!({ "config.get": project_config(json!(null)) }));
    page.asked();
    page.click("setting-row-git.worktreesEnabled");
    assert_eq!(
        page.asked(),
        [saved_in_alpha(
            json!({ "git": { "worktreesEnabled": false } })
        )]
    );
    assert!(page.find(INIT_SCRIPT).is_none());
    assert!(page.find(STOP_SCRIPT).is_some());
}

#[test]
fn holding_the_prompt_is_offered_with_a_script_to_wait_for() {
    let mut page = git(json!({}));
    page.asked();
    assert!(page.find(HOLD).is_none());
    page.type_in(INIT_SCRIPT, "npm ci");
    page.press(INIT_SCRIPT, "Enter");
    page.leave(INIT_SCRIPT);
    assert_eq!(
        page.asked(),
        [saved_in_alpha(json!({ "git": { "initScript": "npm ci" } }))]
    );
    assert!(page.is_checked(HOLD));
    page.click(HOLD);
    let both = json!({ "git": { "initScript": "npm ci", "holdPromptForInitScript": false } });
    assert_eq!(page.asked(), [saved_in_alpha(both)]);
    assert!(!page.is_checked(HOLD));
    page.type_in(INIT_SCRIPT, "");
    page.leave(INIT_SCRIPT);
    let cleared = json!({ "git": { "initScript": null, "holdPromptForInitScript": false } });
    assert_eq!(page.asked(), [saved_in_alpha(cleared)]);
    assert!(page.find(HOLD).is_none());
}

#[test]
fn the_lists_of_files_and_folders_are_taken_apart_when_they_are_saved() {
    const FILES: &str = "aria-label=Files to copy into a worktree";
    const FOLDERS: &str = "aria-label=Folders to link into a worktree";
    for (field, typed, key, list) in [
        (
            FILES,
            ".env, , .env.local",
            "copyFiles",
            json!([".env", ".env.local"]),
        ),
        (
            FILES,
            "config, *.{local,dev}.json",
            "copyFiles",
            json!(["config", "*.{local,dev}.json"]),
        ),
        (
            FOLDERS,
            ".gradle, datasets/fixtures",
            "linkFolders",
            json!([".gradle", "datasets/fixtures"]),
        ),
        (FOLDERS, " ", "linkFolders", json!([])),
    ] {
        let mut page = git(json!({}));
        page.asked();
        page.leave(field);
        assert!(page.asked().is_empty());
        page.type_in(field, typed);
        page.leave(field);
        assert_eq!(
            page.asked(),
            [saved_in_alpha(json!({ "git": { key: list } }))]
        );
    }
}

#[test]
fn each_switch_of_the_git_tab_saves_for_the_project() {
    for (key, was) in [
        ("autoFetch", true),
        ("autoCleanup", true),
        ("linkNodeModules", true),
        ("prAutoRefresh", true),
        ("prBypassCountsAsReady", true),
    ] {
        let mut page = git(json!({}));
        page.asked();
        let row = format!("setting-row-git.{key}");
        assert_eq!(page.is_checked(&row), was, "{key}");
        page.click(&row);
        assert_eq!(
            page.asked(),
            [saved_in_alpha(json!({ "git": { key: !was } }))]
        );
    }
}

const QUESTION: &str = "language-restart-confirm";
const RESTART_NOW: &str = "language-restart-confirm-confirm";

fn languages(answers: Value) -> TabPage {
    let info = json!({ "language.getInfo": { "ok": {
        "shippedLocales": ["en", "zh-CN", "fr"], "osLocale": "en", "suggestion": null, "locale": "en",
    } } });
    TabPage::open("language", json!({}), with(info, answers))
}

fn choose_french(page: &mut TabPage) {
    page.asked();
    page.click("display-language-toggle");
    page.click("display-language-option-fr");
}

#[test]
fn each_language_is_offered_by_its_own_name() {
    let mut page = languages(json!({}));
    assert_eq!(value(&page, "display-language"), "English");
    page.click("display-language-toggle");
    let options = page.elements().into_iter();
    let options = options.filter(|element| element.attribute("role") == Some("option"));
    let options: Vec<_> = options.map(|option| option.text).collect();
    assert_eq!(
        options,
        ["English (en)", "中文(简体) (zh-cn)", "Français (fr)"]
    );
}

#[test]
fn another_language_asks_first_and_the_same_one_does_not() {
    let mut page = languages(json!({}));
    choose_french(&mut page);
    assert!(page.get(QUESTION).text.contains("Switch to Français?"));
    page.click("language-restart-confirm-cancel");
    assert!(page.find(QUESTION).is_none());
    page.click("display-language-toggle");
    page.click("display-language-option-en");
    assert!(page.find(QUESTION).is_none());
    assert!(page.asked().is_empty());
}

#[test]
fn a_second_yes_closes_the_question_and_restarts_nothing() {
    let mut page = languages(json!({}));
    choose_french(&mut page);
    page.click(RESTART_NOW);
    assert_eq!(
        page.asked(),
        [json!(["language.setLanguageAndRestart", ["fr"]])]
    );
    assert!(page.find(QUESTION).is_some());
    // One restart at a time.
    page.click(RESTART_NOW);
    assert!(page.asked().is_empty());
    assert!(page.find(QUESTION).is_none());

    let failed = json!({ "language.setLanguageAndRestart": { "error": "It failed" } });
    let mut page = languages(failed);
    choose_french(&mut page);
    page.click(RESTART_NOW);
    assert!(page.find(QUESTION).is_none());
    let (title, message) = ("Couldn't restart", "Restart Kangentic to apply the change.");
    assert_eq!(page.toasts(), [json!(["error", title, message])]);
}

const TEST: &str = "mcp-connection-test";
const STATUS: &str = "mcp-connection-status";

fn mcp(answer: Value) -> TabPage {
    TabPage::open(
        "mcpServer",
        json!({}),
        json!({ "mcpServer.checkConnection": answer }),
    )
}

#[test]
fn the_connection_is_checked_on_arrival_and_when_asked() {
    let mut page = mcp(json!({ "ok": { "connected": true } }));
    assert_eq!(
        page.asked(),
        [json!(["mcpServer.checkConnection", [{ "explicit": false }]])]
    );
    assert_eq!(page.get(STATUS).text, "Connected");
    answer(&mut page, json!({}));
    page.click(TEST);
    assert_eq!(
        page.asked(),
        [json!(["mcpServer.checkConnection", [{ "explicit": true }]])]
    );
    // Only the button says that it is checked again.
    assert!(page.get(TEST).is_disabled());
    assert_eq!(page.get(STATUS).text, "Connected");
}

#[test]
fn a_connection_that_failed_shows_its_error() {
    for answer in [
        json!({ "ok": { "connected": false, "error": "From Ubuntu: fetch failed: connect ECONNREFUSED" } }),
        json!({ "error": "From Ubuntu: fetch failed: connect ECONNREFUSED" }),
    ] {
        let page = mcp(answer);
        assert_eq!(page.get(STATUS).text, "Failed");
        assert_eq!(
            page.get("mcp-connection-error").text,
            "From Ubuntu: fetch failed: connect ECONNREFUSED"
        );
        assert!(!page.get(TEST).is_disabled());
    }
}

#[test]
fn a_tool_opens_its_documentation_and_a_group_closes() {
    let mut page = TabPage::open("mcpServer", json!({}), json!({}));
    page.asked();
    page.click("mcp-tool-cell");
    let asked = page.asked();
    assert_eq!(asked[0][0], json!("shell.openExternal"));
    assert_eq!(asked.len(), 1);
    let shown = |page: &TabPage| {
        page.get("mcp-tool-group-tasks-toggle")
            .attribute("aria-expanded")
            == Some("true")
    };
    assert!(shown(&page));
    page.click("mcp-tool-group-tasks-toggle");
    assert!(!shown(&page));
    page.click("setting-row-mcpServer.enabled");
    assert_eq!(
        page.asked(),
        [saved(json!({ "mcpServer": { "enabled": false } }))]
    );
    assert!(page.find(TEST).is_none());
}

#[test]
fn each_part_of_the_performance_tab_saves_its_own_setting() {
    let mut page = TabPage::open("performance", json!({}), json!({}));
    for (id, change) in [
        ("closeIdleBrowsers", json!({ "closeIdleBrowsers": false })),
        ("closeIdleBrowsers", json!({ "closeIdleBrowsers": true })),
        ("stayAwake", json!({ "stayAwake": false })),
        ("stayAwake", json!({ "stayAwake": true })),
        ("animationsEnabled", json!({ "animationsEnabled": false })),
    ] {
        page.click(&format!("setting-row-{id}"));
        assert_eq!(page.asked(), [saved(change)]);
    }
}

#[test]
fn the_minutes_until_a_pause_show_while_it_is_on() {
    const SWITCH: &str = "setting-row-agent.idleTimeoutEnabled";
    const MINUTES: &str = "idle-timeout-minutes-value";
    let mut page = TabPage::open("performance", json!({}), json!({}));
    assert!(page.is_checked(SWITCH));
    assert_eq!(value(&page, MINUTES), "30");
    page.click("idle-timeout-minutes-increment");
    assert_eq!(
        page.asked()[0],
        saved(json!({ "agent": { "idleTimeoutMinutes": 31 } }))
    );
    page.click(SWITCH);
    assert_eq!(
        page.asked()[0],
        saved(json!({ "agent": { "idleTimeoutEnabled": false } }))
    );
    assert!(page.find(MINUTES).is_none());
    page.click(SWITCH);
    assert_eq!(value(&page, MINUTES), "31");
}

#[test]
fn the_number_of_agents_shows_while_there_is_a_limit() {
    const SWITCH: &str = "setting-row-agent.maxConcurrentSessionsEnabled";
    const COUNT: &str = "max-concurrent-sessions-value";
    let mut page = TabPage::open("performance", json!({}), json!({}));
    assert!(page.is_checked(SWITCH));
    page.click("max-concurrent-sessions-decrement");
    assert_eq!(
        page.asked()[0],
        saved(json!({ "agent": { "maxConcurrentSessions": 15 } }))
    );
    page.click(SWITCH);
    assert_eq!(
        page.asked()[0],
        saved(json!({ "agent": { "maxConcurrentSessionsEnabled": false } }))
    );
    assert!(page.find(COUNT).is_none());
}

/// With each digit saved, the first one of 12 would hold back every agent but one.
#[test]
fn a_typed_number_of_agents_counts_when_it_is_whole() {
    const COUNT: &str = "max-concurrent-sessions-value";
    let twelve = saved(json!({ "agent": { "maxConcurrentSessions": 12 } }));
    let mut page = TabPage::open("performance", json!({}), json!({}));
    page.asked();
    for typed in ["1", "12"] {
        page.type_in(COUNT, typed);
        assert_eq!(value(&page, COUNT), typed);
        assert!(page.asked().is_empty(), "{typed}");
    }
    page.press(COUNT, "Enter");
    assert_eq!(page.asked()[0], twelve);
}

#[test]
fn an_empty_number_of_agents_saves_nothing() {
    const COUNT: &str = "max-concurrent-sessions-value";
    let mut page = TabPage::open("performance", json!({}), json!({}));
    page.asked();
    for leaves in [false, true] {
        page.type_in(COUNT, "");
        assert_eq!(value(&page, COUNT), "");
        if leaves {
            page.leave(COUNT);
        } else {
            page.press(COUNT, "Enter");
        }
        assert!(page.asked().is_empty(), "leaves {leaves}");
        assert_eq!(value(&page, COUNT), "16");
    }
}

const GRAPHICS: &str = "setting-row-graphicsAccelerationEnabled";
const RESTART: &str = "graphics-restart-confirm-confirm";

#[test]
fn the_graphics_change_only_with_a_restart() {
    let mut page = TabPage::open("performance", json!({}), json!({}));
    page.click(GRAPHICS);
    assert!(page.is_checked(GRAPHICS));
    page.click("graphics-restart-confirm-cancel");
    assert!(page.asked().is_empty());
    page.click(GRAPHICS);
    page.click(RESTART);
    // The second one while the first is on its way is not a second restart.
    page.click(RESTART);
    assert_eq!(
        page.asked(),
        [json!(["gpuHealth.setAccelerationAndRestart", [false]])]
    );
    assert!(page.find(RESTART).is_some());
}

#[test]
fn a_restart_that_failed_says_what_to_do() {
    let failed = json!({ "gpuHealth.setAccelerationAndRestart": { "error": "no" } });
    let mut page = TabPage::open("performance", json!({}), failed);
    page.click(GRAPHICS);
    page.click(RESTART);
    assert_eq!(
        page.toasts(),
        [json!([
            "error",
            "Couldn't restart",
            "Restart Kangentic to apply the change."
        ])]
    );
    assert!(page.find(RESTART).is_none());
}

fn has_default_prompt(page: &TabPage) -> bool {
    value(page, PROMPT).starts_with("<workflow_request>")
}

#[test]
fn the_prompt_is_saved_when_the_field_is_left_and_taken_back() {
    let mut page = TabPage::open("workflows", json!({}), json!({}));
    assert!(has_default_prompt(&page));
    page.leave(PROMPT);
    page.type_in(PROMPT, "Keep it to three tasks.");
    assert!(page.asked().is_empty());
    page.leave(PROMPT);
    let kept = json!({ "workflows": { "agentPrompt": "Keep it to three tasks." } });
    assert_eq!(page.asked(), [saved(kept)]);
    assert_eq!(value(&page, PROMPT), "Keep it to three tasks.");
    page.click("workflow-agent-prompt-reset");
    assert_eq!(
        page.asked(),
        [saved(json!({ "workflows": { "agentPrompt": null } }))]
    );
    assert!(has_default_prompt(&page));
}

#[test]
fn a_blank_prompt_is_the_default_again() {
    for state in [
        json!({}),
        json!({ "global": { "workflows": { "agentPrompt": "Three tasks." } } }),
    ] {
        let mut page = TabPage::open("workflows", state, json!({}));
        page.type_in(PROMPT, " ");
        assert_eq!(value(&page, PROMPT), " ");
        page.leave(PROMPT);
        assert_eq!(
            page.asked(),
            [saved(json!({ "workflows": { "agentPrompt": null } }))]
        );
        assert!(has_default_prompt(&page));
    }
}

#[test]
fn a_prompt_still_being_written_is_saved_when_the_tab_goes() {
    let mut page = TabPage::open("workflows", json!({}), json!({}));
    page.type_in(PROMPT, "Not left yet");
    page.close();
    assert_eq!(
        page.asked(),
        [saved(
            json!({ "workflows": { "agentPrompt": "Not left yet" } })
        )]
    );
}

#[test]
fn the_large_field_edits_a_copy() {
    const FIELD: &str = "workflow-agent-prompt-dialog-field";
    let mut page = TabPage::open("workflows", json!({}), json!({}));
    page.click("workflow-agent-prompt-expand");
    page.type_in(FIELD, "Plan it small.");
    page.click("workflow-agent-prompt-dialog-cancel");
    assert!(page.asked().is_empty());
    page.click("workflow-agent-prompt-expand");
    assert!(value(&page, FIELD).starts_with("<workflow_request>"));
    page.type_in(FIELD, "Plan it small.");
    page.click("workflow-agent-prompt-dialog-field-reset");
    assert!(value(&page, FIELD).starts_with("<workflow_request>"));
    page.type_in(FIELD, "Plan it small.");
    page.click("workflow-agent-prompt-dialog-save");
    assert_eq!(
        page.asked(),
        [saved(
            json!({ "workflows": { "agentPrompt": "Plan it small." } })
        )]
    );
    assert_eq!(value(&page, PROMPT), "Plan it small.");
}

#[test]
fn closing_the_large_field_with_a_change_asks_first() {
    const FIELD: &str = "workflow-agent-prompt-dialog-field";
    const CLOSE: &str = "aria-label=Close dialog";
    let question = "Closing now will discard your edits to the workflow agent prompt.";
    let asks = |page: &TabPage| page.elements()[0].text.contains(question);
    let mut page = TabPage::open("workflows", json!({}), json!({}));
    page.click("workflow-agent-prompt-expand");
    page.type_in(FIELD, "Plan it small.");
    page.click(CLOSE);
    assert!(asks(&page));
    page.click("text:Keep editing");
    assert!(!asks(&page));
    assert_eq!(value(&page, FIELD), "Plan it small.");
    page.click(CLOSE);
    page.click("text:Discard");
    assert!(page.find(FIELD).is_none());
    assert!(page.asked().is_empty());
}

#[test]
fn the_default_prompt_typed_again_is_not_kept_as_a_prompt_of_its_own() {
    let page = TabPage::open("workflows", json!({}), json!({}));
    let default = value(&page, PROMPT);
    let own = json!({ "global": { "workflows": { "agentPrompt": "Three tasks." } } });
    let mut page = TabPage::open("workflows", own, json!({}));
    page.type_in(PROMPT, &default);
    page.leave(PROMPT);
    assert_eq!(
        page.asked(),
        [saved(json!({ "workflows": { "agentPrompt": null } }))]
    );
}

const AGENT: &str = "workflow-agent-setting-agent";
const AGENT_MENU: &str = "workflow-agent-setting-agent-toggle";
const MODEL: &str = "workflow-agent-setting-model";
const EFFORT: &str = "workflow-agent-setting-effort";

fn workflow_agents() -> Value {
    let levels = json!(["low", "high"]);
    let answers = json!({ "streaming": true, "search": true, "model": true, "effort": true, "defaultEffort": "low" });
    json!([
        agent(
            "claude",
            json!({
                "supportsWorkflowAgent": true, "supportsAnswerFromContext": true, "answerCapabilities": answers,
                "capabilities": { "effortLevels": levels, "supportsModelOverride": true, "models": ["haiku"] },
            })
        ),
        // An answer of it takes a model and no effort, and its terminal the other way around.
        agent(
            "codex",
            json!({
                "supportsWorkflowAgent": true, "supportsAnswerFromContext": true,
                "answerCapabilities": { "streaming": true, "search": true, "model": true, "effort": false },
                "capabilities": { "effortLevels": levels },
            })
        ),
        agent(
            "kimi",
            json!({ "supportsAnswerFromContext": true, "capabilities": { "effortLevels": levels } })
        ),
        agent("aider", json!({})),
        agent(
            "gone",
            json!({ "supportsWorkflowAgent": true, "found": false })
        ),
    ])
}

fn workflows(global: Value) -> TabPage {
    let state = json!({ "agents": workflow_agents(), "global": global });
    TabPage::open("workflows", state, json!({}))
}

#[test]
fn an_agent_is_offered_for_what_it_can_do() {
    let mut page = workflows(json!({}));
    assert_eq!(
        page.get(AGENT).attribute("placeholder"),
        Some("Choose an agent")
    );
    assert!(page.find(MODEL).is_none() && page.find(EFFORT).is_none());
    page.click(AGENT_MENU);
    let offered =
        |page: &TabPage, name: &str| page.find(&format!("{AGENT}-option-{name}")).is_some();
    let names = ["claude", "codex", "kimi", "aider", "gone"];
    assert_eq!(
        names.map(|name| offered(&page, name)),
        [true, true, false, false, false]
    );
    page.click(&format!("{AGENT}-option-claude"));
    let chosen = json!({ "workflows": { "agent": "claude", "model": null, "effort": null } });
    assert_eq!(page.asked(), [saved(chosen)]);
    assert!(page.find(MODEL).is_some() && page.find(EFFORT).is_some());
    page.click(AGENT_MENU);
    page.click(&format!("{AGENT}-option-codex"));
    assert_eq!(value(&page, AGENT), "The codex");
    assert!(page.find(MODEL).is_none() && page.find(EFFORT).is_some());
}

#[test]
fn only_a_background_job_names_the_effort_it_starts_with() {
    let choice = json!({ "agent": "claude", "model": "haiku", "effort": null });
    let mut page = workflows(json!({ "workflows": choice, "automation": choice }));
    assert_eq!(
        page.get(EFFORT).attribute("placeholder"),
        Some("Agent default")
    );
    assert_eq!(
        page.get("automation-agent-effort").attribute("placeholder"),
        Some("low")
    );
    page.click("automation-agent-effort-toggle");
    page.click("automation-agent-effort-option-high");
    assert_eq!(
        page.asked(),
        [saved(json!({ "automation": { "effort": "high" } }))]
    );
}

#[test]
fn an_agent_that_cannot_plan_reads_as_none() {
    let mut page = workflows(
        json!({ "workflows": { "agent": "kimi", "model": "kimi-pro", "effort": "low" } }),
    );
    assert_eq!(value(&page, AGENT), "");
    assert_eq!(
        page.get(AGENT).attribute("placeholder"),
        Some("Choose an agent")
    );
    assert!(page.find(MODEL).is_none() && page.find(EFFORT).is_none());
    page.click(AGENT_MENU);
    assert!(page.find(&format!("{AGENT}-option-kimi")).is_none());
}

#[test]
fn the_analytics_id_shows_when_there_is_one() {
    const ID: &str = "privacy-analytics-id";
    for (answer, shown) in [
        (json!({ "ok": "abc-123" }), Some("abc-123")),
        (json!({ "ok": null }), None),
        (json!({ "error": "no" }), None),
    ] {
        let page = TabPage::open(
            "privacy",
            json!({}),
            json!({ "analytics.getClientId": answer }),
        );
        assert_eq!(page.find(ID).map(|id| id.text).as_deref(), shown);
    }
    let mut page = TabPage::open("privacy", json!({}), json!({}));
    page.asked();
    page.click("privacy-contact-email");
    assert_eq!(
        page.asked(),
        [json!([
            "shell.openExternal",
            ["mailto:support@kangentic.com"]
        ])]
    );
}

#[test]
fn a_field_that_was_left_saves_nothing_and_one_being_written_saves_when_the_panel_closes() {
    let mut page = git(json!({}));
    page.asked();
    page.type_in(INIT_SCRIPT, "npm run lint");
    page.close();
    let kept = json!(["config.setProjectOverridesByPath", [ALPHA, { "git": { "initScript": "npm run lint" } }]]);
    assert_eq!(page.asked(), [kept]);
}

#[test]
fn a_stop_script_that_comes_late_is_not_of_the_next_project() {
    let mut page = git(json!({}));
    assert_eq!(page.asked(), [json!(["config.get", ["one"]])]);
    page.inside(|tabs| tabs.app.configs.open_project_settings(BETA, "Beta", None));
    assert_eq!(page.asked(), [json!(["config.get", ["two"]])]);
    // Both wait, and the first one that asked is the first that hears.
    let first = project_config(json!("of the first"))["ok"].clone();
    page.inside(|tabs| tabs.main.release("config.get", first));
    assert!(page.get(STOP_SCRIPT).is_disabled());
    assert_eq!(value(&page, STOP_SCRIPT), "");
    let second = project_config(json!("of the second"))["ok"].clone();
    page.inside(|tabs| tabs.main.release("config.get", second));
    assert_eq!(value(&page, STOP_SCRIPT), "of the second");
}

#[test]
fn the_connection_is_checked_again_when_a_search_shows_it_again() {
    let mut page = mcp(json!({ "ok": { "connected": true } }));
    page.search("connection");
    page.asked();
    assert!(page.find(TEST).is_some());
    page.search("how it works");
    assert!(page.find(TEST).is_none());
    assert!(page.asked().is_empty());
    answer(&mut page, json!({}));
    page.search("connection");
    assert_eq!(
        page.asked(),
        [json!(["mcpServer.checkConnection", [{ "explicit": false }]])]
    );
    // The last answer stays until the next one.
    assert_eq!(page.get(STATUS).text, "Connected");
    assert!(page.get(TEST).is_disabled());
}

#[test]
fn the_question_about_the_graphics_closes_after_a_restart() {
    let answers = json!({ "gpuHealth.setAccelerationAndRestart": { "ok": null } });
    let mut page = TabPage::open("performance", json!({}), answers);
    page.click(GRAPHICS);
    page.click(RESTART);
    assert!(page.find(RESTART).is_none());
    assert!(page.toasts().is_empty());
}
