//! The settings panel: how it opens and closes, what each tab shows, what a search finds, and the settings whose field or switch only a
//! browser shows at work.
mod mcp;
mod search;
mod tabs;
mod terminal;

use serde_json::Value;

use crate::app::{create_project, launch_page, open_settings, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Settings Panel > titlebar gear opens Settings panel with project and system tabs when project is open",
        tabs::opened_by_the_gear,
    ),
    (
        "Settings Panel > each project tab shows its settings",
        tabs::project_tabs,
    ),
    (
        "Settings Panel > each system tab shows its settings",
        tabs::system_tabs,
    ),
    (
        "Settings Panel > hides the analytics ID tile on the Privacy tab while main has no id",
        tabs::no_analytics_id,
    ),
    (
        "Settings Panel > copy button writes the analytics ID to the clipboard and shows a check",
        tabs::copies_the_analytics_id,
    ),
    (
        "Settings Panel > Agent Crash notification switches write to notifications.desktop/toasts.onAgentCrash in global config, not the project override",
        tabs::crash_notifications,
    ),
    (
        "Settings Panel > Terminal tab font size writes to global config, not the project override",
        terminal::size_is_global,
    ),
    (
        "Settings Panel > Terminal tab font size never commits a value above its range while one is typed",
        terminal::size_above_the_range,
    ),
    (
        "Settings Panel > Terminal tab font size marks a rejected value and drops its draft when the setting changes from outside",
        terminal::size_from_outside,
    ),
    (
        "Settings Panel > Terminal tab Font Family offers detected system fonts and accepts a typed value",
        terminal::family_listed_and_typed,
    ),
    (
        "Settings Panel > Terminal tab Font Family shows the live-cleared value, not the stale committed one, while the async config round trip is still pending",
        terminal::family_cleared,
    ),
    (
        "Settings Panel > Terminal tab Font Family filters suggestions as you type and shows an empty state for no matches",
        terminal::family_filters,
    ),
    (
        "Settings Panel > Terminal tab Font Family dropdown closes when clicking outside",
        terminal::family_click_outside,
    ),
    (
        "Settings Panel > Terminal tab Font Family keyboard: ArrowDown moves focus into the option list, Escape closes it",
        terminal::family_by_keyboard,
    ),
    (
        "Settings Panel > toggling Auto-refresh PRs persists git.prAutoRefresh to the project override",
        tabs::refresh_of_pull_requests,
    ),
    (
        "Settings Panel > Escape key closes panel",
        tabs::closed_by_escape,
    ),
    (
        "Settings Panel > permission mode dropdown shows Kimi-specific modes after switching to Kimi agent",
        tabs::permissions_of_another_agent,
    ),
    (
        "Settings Panel > shows MCP Server tab with toggle, grouped tools list, and how it works",
        mcp::shows_the_tools,
    ),
    (
        "Settings Panel > MCP Server tool groups collapse one at a time and return to their defaults on the next visit",
        mcp::groups_collapse,
    ),
    (
        "Settings Panel > a closed MCP Server tool group leaves the tab order, and each toggle names its body",
        mcp::closed_group_takes_no_focus,
    ),
    (
        "Settings Panel > MCP Server groups stop animating with Animations off and with reduced motion",
        mcp::groups_without_motion,
    ),
    (
        "Project Settings via Sidebar > sidebar context menu opens Settings panel",
        tabs::opened_from_the_sidebar,
    ),
    (
        "Settings Search > each search shows the settings it finds and nothing else",
        search::finds,
    ),
    (
        "Settings Search > clearing search returns to normal tab view",
        search::cleared,
    ),
    (
        "Settings Search > Escape clears search before closing panel",
        search::escape_clears_first,
    ),
]);

/// The app with a project, and the settings still closed.
#[track_caller]
fn with_project() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Settings Test {}", run_id()));
    page
}

/// The settings of a project, on this tab.
#[track_caller]
fn settings_on(tab: &str) -> Page {
    let page = with_project();
    open_settings(&page);
    open_tab(&page, tab);
    page
}

/// Opens a tab from the list on the left.
#[track_caller]
fn open_tab(page: &Page, name: &str) {
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", name))
        .click();
}

fn header(page: &Page) -> Locator {
    page.locator(r#"h2:has-text("Settings")"#)
}

/// Closes the panel by Escape. An open menu takes the first press and a search the next, and only then the panel goes.
#[track_caller]
fn close_settings(page: &Page) {
    // The name of the arrow changes together with the menu. The menu itself stays a moment longer, while it fades.
    let open_menu = page
        .get_by_test_id("settings-panel")
        .locator(r#"button[aria-label="Close dropdown"]"#)
        .first();
    if open_menu.is_visible() {
        page.press("Escape");
        expect(&open_menu).timeout(2_000).to_be_hidden();
    }
    let search = page.get_by_test_id("settings-search");
    if search.is_visible() && !search.input_value().is_empty() {
        page.press("Escape");
        expect(&search).timeout(1_000).to_have_value("");
    }
    page.press("Escape");
    header(page).wait_hidden(2_000);
}

/// What is saved for all projects.
#[track_caller]
fn saved_for_all(page: &Page) -> Value {
    page.evaluate("async () => window.electronAPI.config.getGlobal()")
}

/// What is saved for this project alone.
#[track_caller]
fn saved_for_project(page: &Page) -> Value {
    page.evaluate("async () => window.electronAPI.config.getProjectOverrides()")
}
