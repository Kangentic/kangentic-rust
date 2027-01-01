//! How the panel opens and closes, and the tabs with what they show.
use super::{
    close_settings, header, open_tab, saved_for_all, saved_for_project, settings_on, with_project,
};
use crate::app::open_settings;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;

fn button(page: &Page, name: &str) -> Locator {
    page.get_by_role(&Role::named("button", name))
}

fn exact_button(page: &Page, name: &str) -> Locator {
    page.get_by_role(&Role::exactly("button", name))
}

/// Board, Prompts and Task are also words of the board behind the panel.
fn listed_tab(page: &Page, name: &str) -> Locator {
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", name))
}

fn worktrees_switch(page: &Page) -> Locator {
    page.get_by_role(&Role::named("switch", "Worktrees"))
}

pub fn opened_by_the_gear() {
    let page = with_project();
    open_settings(&page);
    expect(&header(&page)).to_be_visible();

    // Terminal saves for all projects, so there is one tab of this name and not two.
    for tab in [
        button(&page, "General"),
        exact_button(&page, "Theme"),
        exact_button(&page, "Agent"),
        button(&page, "Git"),
        button(&page, "Shortcuts"),
        listed_tab(&page, "Board"),
        listed_tab(&page, "Prompts"),
        listed_tab(&page, "Task"),
        button(&page, "Changes"),
        exact_button(&page, "Terminal"),
        button(&page, "Behavior"),
        exact_button(&page, "Hotkeys"),
        button(&page, "MCP Server"),
        button(&page, "Notifications"),
        button(&page, "Privacy"),
    ] {
        expect(&tab).to_be_visible();
    }
    // The first group of the system tabs has no heading.
    let list = page.get_by_test_id("settings-tab-list");
    expect(&list.get_by_text_exactly("Advanced")).to_be_visible();
    expect(&list.get_by_text_exactly("Other")).to_be_visible();

    // The gear stays lit while the panel is open, and the board stays behind it.
    expect(&page.get_by_test_id("settings-button")).to_have_class(pattern("bg-surface-hover", ""));
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#)).to_be_attached();
    expect(&page.locator(r#"[data-swimlane-name="Planning"]"#)).to_be_attached();
    expect(&page.get_by_test_id("settings-search")).to_be_visible();
    // The heading over the system tabs says already that they are for all projects.
    expect(&button(&page, "Behavior")).to_have_accessible_description("");
    close_settings(&page);
}

pub fn project_tabs() {
    let page = settings_on("Theme");
    expect(&page.get_by_test_id("setting-row-theme")).to_be_visible();
    expect(&page.get_by_test_id("theme-grid")).to_be_visible();

    open_tab(&page, "Git");
    expect(&worktrees_switch(&page)).to_be_visible();
    expect(&page.get_by_text_exactly("Default base branch")).to_be_visible();

    open_tab(&page, "Agent");
    expect(&page.get_by_text("Claude Code Path")).to_be_visible();
    // The mock has found the agent, so nothing says that it is missing.
    let detect = exact_button(&page, "Re-detect agent");
    expect(&detect).to_be_visible();
    expect(&detect).to_have_accessible_description("");
    page.locator(r#"input[data-testid="agent-permission-mode"]"#)
        .click();
    let options = page.locator("[data-combobox-option]");
    options.first().wait_visible(5_000);
    assert_eq!(
        options.all_text_contents(),
        [
            "Plan (Read-Only)",
            "Don't Ask (Deny Unless Allowed)",
            "Default (Allowlist)",
            "Accept Edits",
            "Auto (Classifier)",
            "Bypass (Unsafe)",
        ]
    );
    close_settings(&page);
}

pub fn system_tabs() {
    // Somebody who wants the data about them deleted tells this id, so it has to be that of the core. This one is the mock's.
    let page = settings_on("Privacy");
    let copy = page.get_by_test_id("privacy-analytics-id-copy");
    expect(&page.get_by_test_id("privacy-analytics-id"))
        .to_have_text("3f9a6c2e8b1d4f7a9e0c5b2d6a8f1e4c");
    expect(&copy).to_be_visible();
    expect(
        &page
            .get_by_test_id("settings-panel")
            .get_by_text_exactly("Analytics ID"),
    )
    .to_be_visible();
    expect(&button(&page, "Copy analytics ID")).to_be_visible();
    expect(&copy).to_have_accessible_name("Copy analytics ID");

    open_tab(&page, "Behavior");
    // This choice never did anything, and it is gone.
    expect(&page.get_by_text_exactly("When max sessions are reached")).to_have_count(0);
    expect_words(
        &page,
        &[
            "Auto-Focus Idle Sessions",
            "Auto-Resume Agents on Restart",
            "Close on Outside Click",
            "Restore Window Position",
        ],
    );

    open_tab(&page, "Board");
    expect(&page.get_by_text_exactly("Column width")).to_be_visible();
    expect(&page.get_by_role(&Role::named("region", "kangentic.json"))).to_be_visible();
    expect(&page.get_by_role(&Role::exactly("switch", "Auto-apply changes"))).to_be_visible();
    expect(&page.get_by_text_exactly("Terminal panel")).to_be_visible();
    expect(&page.get_by_text_exactly("Status bar")).to_be_visible();
    // Animations are of the whole app, so their switch is on the next tab and not here.
    let animations = page.get_by_test_id("setting-row-animationsEnabled");
    expect(&animations).to_have_count(0);

    open_tab(&page, "Performance");
    expect(&page.get_by_test_id("setting-row-graphicsAccelerationEnabled")).to_be_visible();
    expect(&animations).to_be_visible();
    // It is for an app that turned the graphics card off by itself.
    expect(&page.get_by_test_id("graphics-acceleration-notice")).to_have_count(0);

    task_tab(&page);

    open_tab(&page, "Changes");
    expect_words(
        &page,
        &[
            "Default Diff Scope",
            "Ignore Whitespace",
            "Collapse Unchanged Regions",
            "File Sort",
            "Flat File List",
        ],
    );

    open_tab(&page, "Notifications");
    for event in ["Agent Idle", "Agent Crash", "Plan Complete"] {
        expect(&page.get_by_text(event)).to_be_visible();
    }
    for channel in ["toast", "desktop"] {
        let switch = format!("notify-channel-onWorkflowComplete-{channel}");
        expect(&page.get_by_test_id(&switch)).to_have_attribute("aria-checked", "true");
    }
    expect(&page.get_by_text("Maximum toasts on screen")).to_be_visible();
    expect(&page.get_by_text("How long toasts appear, in seconds")).to_be_visible();

    terminal_tab(&page);
    close_settings(&page);
}

#[track_caller]
fn expect_words(page: &Page, all: &[&str]) {
    for words in all {
        expect(&page.locator(&format!("text={words}"))).to_be_visible();
    }
}

#[track_caller]
fn task_tab(page: &Page) {
    open_tab(page, "Task");
    expect_words(page, &["Card Density", "Card Preview"]);
    let latest = page
        .get_by_test_id("card-preview-choice")
        .get_by_role(&Role::named("radio", "Latest"));
    expect(&latest).to_have_attribute("aria-checked", "true");
    expect_words(page, &["Ticket Numbers"]);
    for row in ["setting-row-showTaskPriority", "setting-row-showTaskLabels"] {
        expect(&page.get_by_test_id(row)).to_have_attribute("aria-checked", "true");
    }
    expect(&page.get_by_text("Context Bar")).to_be_visible();
    expect(&page.get_by_role(&Role::exactly("heading", "Context bar"))).to_be_visible();
    expect(&page.get_by_role(&Role::exactly("switch", "Rate limits"))).to_be_visible();
    // What the row is about stands behind its icon.
    expect(&exact_button(page, "About Rate limits"))
        .to_have_accessible_description(pattern(r"^Claude 5h \/ weekly quota bars", ""));
}

#[track_caller]
fn terminal_tab(page: &Page) {
    open_tab(page, "Terminal");
    expect(&page.get_by_test_id("setting-row-terminal.shell")).to_be_visible();
    for label in ["Font size", "Font family", "Cursor style"] {
        expect(&page.get_by_text_exactly(label)).to_be_visible();
    }
    // Two rows that were taken out.
    expect(&page.get_by_text("Word delete on Backspace")).to_have_count(0);
    expect(&page.get_by_test_id("setting-row-terminal.scrollbackLines")).to_have_count(0);

    let colors = page.get_by_test_id("setting-row-terminal.colors");
    for part in ["background", "foreground", "cursor"] {
        expect(&colors.get_by_test_id(&format!("terminal-color-swatch-{part}"))).to_be_visible();
    }
    colors
        .get_by_test_id("terminal-color-swatch-background")
        .click();
    let custom = exact_button(page, "Custom color");
    expect(&custom).to_be_visible();
    page.press("Escape");
    expect(&custom).to_have_count(0);
    expect(&colors.get_by_test_id("terminal-colors-reset-all")).to_be_visible();
}

/// The core has no id until its statistics have started. Then there is no tile, and not an empty one with a button.
pub fn no_analytics_id() {
    let page = with_project();
    page.evaluate("() => { window.__mockAnalyticsClientId = null; }");
    open_settings(&page);
    open_tab(&page, "Privacy");
    expect(&page.get_by_test_id("settings-panel")).to_contain_text("Privacy");
    expect(&page.get_by_test_id("privacy-analytics-id")).to_have_count(0);
    expect(&page.get_by_test_id("privacy-analytics-id-copy")).to_have_count(0);
    close_settings(&page);
}

pub fn copies_the_analytics_id() {
    let page = with_project();
    page.evaluate(
        "() => {
          const writeText = async (text) => { window.__copiedValue = text; };
          Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
        }",
    );
    open_settings(&page);
    open_tab(&page, "Privacy");
    let shown = page.get_by_test_id("privacy-analytics-id").text_content();
    assert_ne!(shown, "");
    let copy = page.get_by_test_id("privacy-analytics-id-copy");
    let check = copy.locator("svg.lucide-check");
    expect(&check).to_have_count(0);
    copy.click();
    expect(&check).to_be_visible();
    assert_eq!(page.evaluate("() => window.__copiedValue"), shown);
    close_settings(&page);
}

/// Each channel of an event has a switch. It saves for all projects, and leaves the other channel and the other events alone.
pub fn crash_notifications() {
    let page = settings_on("Notifications");
    let toast = page.get_by_test_id("notify-channel-onAgentCrash-toast");
    let desktop = page.get_by_test_id("notify-channel-onAgentCrash-desktop");
    let saved = || saved_for_all(&page)["notifications"].take();
    let expect_toast_saved = |is_on: bool| {
        poll(|| saved()["toasts"]["onAgentCrash"].take())
            .timeout(3_000)
            .to_be(is_on);
    };

    let before = saved();
    assert_eq!(before["desktop"]["onAgentCrash"], true);
    assert_eq!(before["toasts"]["onAgentCrash"], true);
    expect(&toast).to_have_attribute("aria-checked", "true");
    expect(&desktop).to_have_attribute("aria-checked", "true");

    toast.click();
    expect_toast_saved(false);
    assert_eq!(saved()["desktop"]["onAgentCrash"], true);
    expect(&toast).to_have_attribute("aria-checked", "false");
    expect(&desktop).to_have_attribute("aria-checked", "true");

    let after = saved();
    for (channel, setting) in [
        ("desktop", "onAgentIdle"),
        ("desktop", "onPlanComplete"),
        ("desktop", "onSpawnStalled"),
        ("toasts", "onAgentIdle"),
        ("toasts", "onPlanComplete"),
        ("toasts", "onSpawnStalled"),
        ("toasts", "durationSeconds"),
        ("toasts", "maxCount"),
    ] {
        assert_eq!(
            after[channel][setting], before[channel][setting],
            "{channel}.{setting} changed"
        );
    }
    let own = saved_for_project(&page);
    assert!(
        own["notifications"]["desktop"]
            .get("onAgentCrash")
            .is_none(),
        "the project has it too: {own}"
    );

    toast.click();
    expect_toast_saved(true);
    close_settings(&page);
}

/// A new project has a copy of all settings that it can have for itself, so a switch that saved for all projects would change nothing here.
pub fn refresh_of_pull_requests() {
    let page = settings_on("Git");
    let switch = page.get_by_role(&Role::named("switch", "Auto-refresh PRs"));
    expect(&switch).to_have_attribute("aria-checked", "true");
    for is_on in [false, true] {
        switch.click();
        expect(&switch).to_have_attribute("aria-checked", is_on.to_string());
        poll(|| saved_for_project(&page)["git"]["prAutoRefresh"].take())
            .timeout(3_000)
            .to_be(is_on);
    }
    close_settings(&page);
}

pub fn closed_by_escape() {
    let page = with_project();
    open_settings(&page);
    expect(&header(&page)).to_be_visible();
    page.press("Escape");
    header(&page).wait_hidden(2_000);
}

/// Another agent has permissions of its own, and starts with the one that it names as its default.
pub fn permissions_of_another_agent() {
    let page = settings_on("Agent");
    page.locator(r#"input[data-testid="project-default-agent"]"#)
        .click();
    page.get_by_test_id("project-default-agent-option-kimi")
        .click();

    let permission = page.locator(r#"input[data-testid="agent-permission-mode"]"#);
    // Escape would close the panel, so the menu is closed by its arrow.
    let close_menu = page
        .locator(r#"div:has(> input[data-testid="agent-permission-mode"])"#)
        .locator(r#"button[aria-label="Close dropdown"]"#);
    let options = page.locator("[data-combobox-option]");
    poll(|| {
        permission.click();
        options.first().wait_visible(3_000);
        let texts = options.all_text_contents();
        close_menu.click();
        texts
    })
    .timeout(3_000)
    .to_be([
        "Plan (Read-Only)",
        "Always Ask",
        "Ask When Needed (YOLO)",
        "Never Ask (Auto)",
    ]);
    expect(&permission).to_have_value("Always Ask");
    close_settings(&page);
}

pub fn opened_from_the_sidebar() {
    let page = with_project();
    page.locator(r#"[role="button"]"#)
        .having_text("Settings Test")
        .first()
        .right_click();
    let item = page
        .locator(".fixed.bg-surface-raised")
        .locator("text=Project settings");
    expect(&item).to_be_visible();
    item.click();
    header(&page).wait_visible(3_000);
    expect(&header(&page)).to_be_visible();

    // It is the same panel with all tabs, and no smaller one for a project.
    for tab in [
        button(&page, "General"),
        exact_button(&page, "Terminal"),
        exact_button(&page, "Agent"),
        button(&page, "Git"),
        listed_tab(&page, "Board"),
        button(&page, "MCP Server"),
        button(&page, "Behavior"),
    ] {
        expect(&tab).to_be_visible();
    }
    open_tab(&page, "Agent");
    expect(&page.get_by_text("Claude Code Path")).to_be_visible();

    let search = page.get_by_test_id("settings-search");
    expect(&search).to_be_visible();
    search.fill("worktree");
    expect(&worktrees_switch(&page)).to_be_visible();

    // Without a search, one Escape closes it.
    search.fill("");
    page.press("Escape");
    expect(&header(&page)).not().timeout(2_000).to_be_visible();
}
