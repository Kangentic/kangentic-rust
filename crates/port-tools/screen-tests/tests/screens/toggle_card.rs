//! The switches of the settings and of the Column Manager. Without these a click beside a switch or a key could do nothing, a click on the
//! info icon could change a setting that the user only wanted to read about, and a changed setting could be lost.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, open_settings};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "CardToggleRow click-anywhere invariant > clicking the label text flips the row's switch",
        click_on_the_label,
    ),
    (
        "CardToggleRow click-anywhere invariant > clicking empty space in the tile flips the row's switch",
        click_beside_the_label,
    ),
    (
        "ToggleCard keyboard activation > Space toggles the switch",
        space_key,
    ),
    (
        "ToggleCard keyboard activation > Enter toggles the switch",
        enter_key,
    ),
    (
        "Context bar rows click-anywhere invariant > clicking the row label text flips aria-checked on that row only",
        only_its_own_row,
    ),
    (
        "Settings card header > MCP Server card renders its icon and a named switch in the header",
        header_with_icon_and_switch,
    ),
    (
        "Settings card header > MCP Server header switch toggles and hides the tool list while off",
        header_switch_hides_the_list,
    ),
    (
        "Settings card header > a click anywhere on the header flips its switch, but a click on its info icon does not",
        click_on_the_header,
    ),
    (
        "Settings card header > every switch on a tab ends on one right edge, header switches included",
        one_right_edge,
    ),
    (
        "Settings card header > a card's icon and its tiles' content start on one left edge",
        one_left_edge,
    ),
    (
        "Settings card header > a group tile's header keeps the tile edges for its content and clears them with its hover fill",
        edges_of_a_group,
    ),
    (
        "Settings card header > a header's click target is tile-shaped and stands apart from the first tile",
        shape_of_a_header,
    ),
    (
        "Settings card header > a header whose prerequisite is off still flips, and turns the prerequisite on",
        header_that_needs_another_setting,
    ),
    (
        "CardToggleRow filter detach > searching \"font\" removes Behavior tab toggles from the DOM",
        gone_when_the_search_finds_others,
    ),
    (
        "Behavior/Board tab CardToggleRow persistence > clicking Auto-focus idle sessions persists autoFocusIdleSession to global config",
        saves_auto_focus,
    ),
    (
        "Behavior/Board tab CardToggleRow persistence > clicking Auto-resume agents on restart persists agent.autoResumeSessionsOnRestart",
        saves_auto_resume,
    ),
    (
        "Behavior/Board tab CardToggleRow persistence > clicking Auto-apply changes persists skipBoardConfigConfirm to global config",
        saves_auto_apply,
    ),
    (
        "BrowserAutomationTab master-switch gating > capability switches are hidden while the master switch is off",
        nothing_below_a_switch_that_is_off,
    ),
    (
        "BrowserAutomationTab master-switch gating > capability switches show while the master switch is on, with Only localhost under navigation",
        switches_below_one_that_is_on,
    ),
    (
        "BrowserAutomationTab master-switch gating > a click on a row's label or description flips that row's switch only",
        one_switch_among_others,
    ),
    (
        "ToggleCard info icon > a ToggleCard with `info` renders an Info icon and describes the switch with it",
        info_icon,
    ),
    (
        "ToggleCard info icon > a ToggleCard without `info` renders no Info icon",
        no_info_icon,
    ),
    (
        "ToggleCard info icon > clicking the info icon does not toggle the switch",
        click_on_the_info_icon,
    ),
]);

const AUTO_FOCUS: &str = "Auto-focus idle sessions";
const HAND_OFF: &str = "Hand off context when the agent changes";

/// This tab of the settings in a new project, with these settings changed first.
#[track_caller]
fn open_tab(tab: &str, settings: &Value) -> Page {
    let page = launch_page();
    create_project(&page, "ToggleCard Test");
    // The page has a copy of the settings, and has to read them again.
    page.evaluate_with(
        "async (settings) => {
          await window.electronAPI.config.set(settings);
          await window.__zustandStores.config.getState().loadConfig();
        }",
        settings,
    );
    open_settings(&page);
    // Board is also the name of a button behind the settings.
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", tab))
        .click();
    page
}

fn switch(page: &Page, name: &str) -> Locator {
    page.get_by_role(&Role::exactly("switch", name))
}

#[track_caller]
fn expect_on(switch: &Locator, is_on: bool) {
    expect(switch).to_have_attribute("aria-checked", is_on.to_string());
}

/// What is saved now under a name such as `agent.model`.
#[track_caller]
fn saved(page: &Page, name: &str) -> Value {
    page.evaluate_with(
        "async (name) => name.split('.').reduce((value, key) => value[key], await window.electronAPI.config.getGlobal())",
        name,
    )
}

#[track_caller]
fn open_auto_focus() -> (Page, Locator) {
    let page = open_tab("Behavior", &json!({ "autoFocusIdleSession": false }));
    let switch = switch(&page, AUTO_FOCUS);
    expect_on(&switch, false);
    (page, switch)
}

fn click_on_the_label() {
    let (_page, switch) = open_auto_focus();
    // The switch lies in its tile beside the label.
    let tile = switch.locator("..");
    tile.get_by_text_exactly(AUTO_FOCUS).click();
    expect_on(&switch, true);
}

fn click_beside_the_label() {
    let (_page, switch) = open_auto_focus();
    let tile = switch.locator("..");
    let area = present(tile.try_bounding_box(), "the place of the tile");
    // Near its upper edge there is no text and no control.
    tile.click_with(Click {
        position: Some((area.width / 2.0, 3.0)),
        ..Click::default()
    });
    expect_on(&switch, true);
}

fn space_key() {
    let (page, switch) = open_auto_focus();
    switch.focus();
    page.press("Space");
    expect_on(&switch, true);
}

fn enter_key() {
    let (page, switch) = open_auto_focus();
    switch.focus();
    page.press("Enter");
    expect_on(&switch, true);
}

fn only_its_own_row() {
    let page = open_tab("Task", &json!({ "contextBar": { "showShell": true } }));
    let shell = switch(&page, "Shell name");
    expect_on(&shell, true);
    shell
        .locator("..")
        .get_by_text_exactly("Shell name")
        .click();
    expect_on(&shell, false);
    expect_on(&switch(&page, "Version"), true);
}

/// The tab of the MCP server, its card and the switch in the header of the card.
#[track_caller]
fn open_mcp_server() -> (Page, Locator, Locator) {
    let page = open_tab("MCP Server", &json!({ "mcpServer": { "enabled": true } }));
    let card = page.locator(r#"section[aria-label="MCP server"]"#);
    let switch = page.get_by_role(&Role::named("switch", "MCP server"));
    (page, card, switch)
}

fn header_with_icon_and_switch() {
    let (_page, card, switch) = open_mcp_server();
    expect(&card).to_be_visible();
    expect(&card.locator("svg").first()).to_be_visible();
    expect(&switch).to_be_visible();
}

fn header_switch_hides_the_list() {
    let (page, _card, switch) = open_mcp_server();
    let tasks = page.get_by_test_id("mcp-tool-group-tasks");
    expect_on(&switch, true);
    expect(&tasks).to_be_visible();

    switch.click();
    expect_on(&switch, false);
    expect(&tasks).to_have_count(0);
}

fn click_on_the_header() {
    let (_page, card, switch) = open_mcp_server();
    expect_on(&switch, true);
    card.locator("h3").click();
    expect_on(&switch, false);

    // Who reads how it works does not want to change it.
    card.get_by_role(&Role::named("button", pattern("^About MCP server", "")))
        .click();
    expect_on(&switch, false);

    card.locator("p").first().click();
    expect_on(&switch, true);
}

fn one_right_edge() {
    let page = open_tab("Git", &json!({}));
    expect(&page.get_by_role(&Role::named("switch", "Worktrees"))).to_be_visible();
    let edges: Vec<f64> = page.read(
        r#"() => [...document.querySelectorAll('section[aria-label] [role="switch"]')]
          .map((element) => element.getBoundingClientRect().right)"#,
        (),
    );
    assert!(edges.len() > 3, "{edges:?}");
    let last = edges.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let first = edges.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(last - first < 1.0, "{edges:?}");
}

/// The tab about Git with the card Worktrees open, and the switch of that card.
#[track_caller]
fn open_worktrees() -> (Page, Locator) {
    let page = open_tab("Git", &json!({ "git": { "worktreesEnabled": true } }));
    let switch = switch(&page, "Worktrees");
    expect(&switch).to_be_visible();
    (page, switch)
}

fn one_left_edge() {
    let (page, _switch) = open_worktrees();
    let cards: Vec<(String, f64, f64)> = page.read(
        r#"() => [...document.querySelectorAll('[data-testid="settings-panel"] section[aria-label]')].flatMap((card) => {
          const icon = card.children[0]?.querySelector('span[aria-hidden="true"]');
          const content = card.children[1]?.children[0]?.firstElementChild;
          if (!icon || !content) return [];
          return [[card.getAttribute('aria-label'), icon.getBoundingClientRect().left, content.getBoundingClientRect().left]];
        })"#,
        (),
    );
    let is_there = |wanted: &&str| cards.iter().any(|(label, ..)| label == wanted);
    assert!(
        ["Branches", "Worktrees", "Pull requests"]
            .iter()
            .all(is_there),
        "{cards:?}"
    );
    for (label, icon, content) in &cards {
        assert!(
            (icon - content).abs() <= 1.5,
            "{label}: the icon begins at {icon} and the tile at {content}"
        );
    }
}

/// Where the parts of the card with the tools of the MCP server begin and end.
#[derive(Debug, Deserialize)]
struct Edges {
    icon_left: f64,
    switch_right: f64,
    /// `None` for one that has no button, no label or no arrow.
    groups: Vec<Option<Group>>,
}

/// A group of tools. A button fills its header, and has a color while the pointer is on it.
#[derive(Debug, Deserialize)]
struct Group {
    name: String,
    label_left: f64,
    arrow_right: f64,
    /// How far the button stays away from the edges of the group.
    inset_left: f64,
    inset_right: f64,
    is_open: bool,
    /// From the button to the first tool.
    gap: Option<f64>,
}

impl Edges {
    fn are_right(&self) -> bool {
        // All groups, in their order.
        let wanted = [
            "tasks",
            "artifacts",
            "board",
            "workflows",
            "sessions",
            "browser",
            "diagnostics",
        ];
        let names = self.groups.iter().flatten().map(|group| &group.name);
        self.groups.len() == wanted.len()
            && names.eq(wanted)
            && self.groups.iter().flatten().all(|group| {
                (group.label_left - self.icon_left).abs() <= 1.5
                    && (group.arrow_right - self.switch_right).abs() <= 1.5
                    && group.inset_left >= 2.0
                    && group.inset_right >= 2.0
                    // The tools of a closed group have no height, so there is nothing to stay away from.
                    && (!group.is_open || group.gap.is_some_and(|gap| gap >= 6.0))
            })
    }
}

fn edges_of_a_group() {
    let (page, _card, _switch) = open_mcp_server();
    expect(&page.get_by_test_id("mcp-tool-group-tasks")).to_be_visible();
    let edges = || -> Option<Edges> {
        page.read(
            r#"() => {
              const place = (element) => element.getBoundingClientRect();
              const card = document.querySelector('[data-testid="settings-panel"] section[aria-label="MCP server"]');
              const icon = card?.children[0]?.querySelector('span[aria-hidden="true"]');
              const headerSwitch = card?.querySelector('[role="switch"]');
              if (!icon || !headerSwitch) return null;
              const groups = [...card.querySelectorAll('section[data-testid^="mcp-tool-group-"]')].map((group) => {
                const button = group.querySelector('button[aria-expanded]');
                const label = button?.firstElementChild;
                const arrow = button?.querySelector('.card-group-chevron');
                if (!label || !arrow) return null;
                const tool = group.querySelector('[data-testid="mcp-tool-cell"]');
                return {
                  name: group.getAttribute('data-testid').replace('mcp-tool-group-', ''),
                  label_left: place(label).left,
                  arrow_right: place(arrow).right,
                  inset_left: place(button).left - place(group).left,
                  inset_right: place(group).right - place(button).right,
                  is_open: button.getAttribute('aria-expanded') === 'true',
                  gap: tool ? place(tool).top - place(button).bottom : null,
                };
              });
              return { icon_left: place(icon).left, switch_right: place(headerSwitch).right, groups };
            }"#,
            (),
        )
    };
    // The panel may still move while it opens.
    poll(edges).until(|edges| edges.as_ref().is_some_and(Edges::are_right));
}

fn shape_of_a_header() {
    let (_page, switch) = open_worktrees();
    let shape = switch.evaluate(
        "(element) => {
          const header = element.parentElement;
          const outer = header.getBoundingClientRect();
          const tile = header.closest('section').children[1].children[0].getBoundingClientRect();
          return [
            header.className.includes('hover:bg-'),
            Math.abs(outer.left - tile.left), Math.abs(outer.right - tile.right), tile.top - outer.bottom,
          ];
        }",
    );
    let (has_fill, left, right, gap): (bool, f64, f64, f64) =
        serde_json::from_value(shape).expect("a flag and three numbers");
    // What was measured is what gets a color under the pointer.
    assert!(has_fill);
    assert!(left < 1.0, "{left}");
    assert!(right < 1.0, "{right}");
    assert!(gap >= 4.0, "{gap}");
}

fn header_that_needs_another_setting() {
    let page = open_tab(
        "Knowledge Graph",
        &json!({ "knowledgeGraph": { "indexingEnabled": false, "enabled": false } }),
    );
    let card = page.locator(r#"section[aria-label="Knowledge Graph"]"#);
    expect(&card).to_contain_text("Needs indexing");
    expect(&card).to_contain_text("Finds your work by meaning and answers questions.");

    card.locator("h3").click();
    expect_on(
        &page.get_by_role(&Role::named("switch", "Knowledge Graph")),
        true,
    );
    expect(&card).not().to_contain_text("Needs indexing");
}

fn gone_when_the_search_finds_others() {
    let page = open_tab("Behavior", &json!({}));
    let auto_resume = switch(&page, "Auto-resume agents on restart");
    expect(&auto_resume).to_be_attached();
    // Only settings of the terminal have this word.
    let search = page.get_by_test_id("settings-search");
    search.fill("font");
    expect(&auto_resume).not().to_be_attached();

    // The first Escape clears the search.
    page.press("Escape");
    expect(&search).timeout(1_000).to_have_value("");
}

fn saves_auto_focus() {
    let (page, switch) = open_auto_focus();
    for is_on in [true, false] {
        switch.click();
        expect_on(&switch, is_on);
        poll(|| saved(&page, "autoFocusIdleSession"))
            .timeout(3_000)
            .to_be(is_on);
    }
}

fn saves_auto_resume() {
    let page = open_tab(
        "Behavior",
        &json!({ "agent": { "autoResumeSessionsOnRestart": false } }),
    );
    let switch = switch(&page, "Auto-resume agents on restart");
    expect_on(&switch, false);
    switch.click();
    expect_on(&switch, true);
    poll(|| saved(&page, "agent.autoResumeSessionsOnRestart"))
        .timeout(3_000)
        .to_be(true);
}

fn saves_auto_apply() {
    let page = open_tab("Board", &json!({ "skipBoardConfigConfirm": false }));
    let switch = switch(&page, "Auto-apply changes");
    expect_on(&switch, false);
    for is_on in [true, false] {
        switch.click();
        expect_on(&switch, is_on);
        poll(|| saved(&page, "skipBoardConfigConfirm"))
            .timeout(3_000)
            .to_be(is_on);
    }
}

fn named_switch(page: &Page, name: &str) -> Locator {
    page.get_by_role(&Role::named("switch", name))
}

fn nothing_below_a_switch_that_is_off() {
    let page = open_tab(
        "Browser automation",
        &json!({ "browserAutomation": { "enabled": false } }),
    );
    expect_on(&named_switch(&page, "Browser automation"), false);
    expect(&named_switch(&page, "Allow interaction")).to_have_count(0);
    expect(&named_switch(&page, "Allow eval")).to_have_count(0);
}

fn switches_below_one_that_is_on() {
    let page = open_tab(
        "Browser automation",
        &json!({ "browserAutomation": { "enabled": true, "allowNavigation": true } }),
    );
    let only_localhost = named_switch(&page, "Only localhost");
    expect_on(&named_switch(&page, "Browser automation"), true);
    expect(&named_switch(&page, "Allow interaction")).to_be_visible();
    expect(&only_localhost).to_be_visible();

    // It says where an agent may go, which means nothing when it may go nowhere.
    named_switch(&page, "Allow navigation").click();
    expect(&only_localhost).to_have_count(0);
}

fn one_switch_among_others() {
    let page = open_tab(
        "Browser automation",
        &json!({ "browserAutomation": { "enabled": true, "allowNavigation": true, "allowEval": false } }),
    );
    let eval = named_switch(&page, "Allow eval");
    let interaction = named_switch(&page, "Allow interaction");
    let interaction_before = interaction
        .get_attribute("aria-checked")
        .unwrap_or_default();
    expect_on(&eval, false);

    page.locator(r#"section[aria-label="Browser automation"]"#)
        .get_by_text_exactly("Allow eval")
        .click();
    expect_on(&eval, true);
    expect(&interaction).to_have_attribute("aria-checked", interaction_before);
    expect_on(&named_switch(&page, "Browser automation"), true);
}

/// The Column Manager on Code Review. That column starts an agent, so it has the switch about the hand-over.
#[track_caller]
fn open_column_manager() -> Page {
    let page = launch_page();
    create_project(&page, "ToggleCard Test");
    page.locator(r#"[data-swimlane-name="Code Review"]"#)
        .locator("text=Code Review")
        .click();
    expect(&page.get_by_test_id("board-manager-dialog"))
        .timeout(3_000)
        .to_be_visible();
    page
}

fn info_icon() {
    let page = open_column_manager();
    let hand_off = named_switch(&page, HAND_OFF);
    expect(&hand_off).to_be_visible();
    let info = hand_off.get_by_test_id("toggle-card-info");
    expect(&info).to_have_count(1);
    expect(&info.locator("svg")).to_be_visible();
    // Only a pointer reaches the icon. So the switch says the text to those who use keys or a screen reader.
    expect(&hand_off).to_have_accessible_description(pattern(
        "Kangentic injects the previous session's transcript as the first message",
        "",
    ));
}

fn no_info_icon() {
    let page = open_column_manager();
    let start_agent = named_switch(&page, "Start an agent here");
    expect(&start_agent).to_be_visible();
    expect(&start_agent.get_by_test_id("toggle-card-info")).to_have_count(0);
    expect(&start_agent).to_have_accessible_description("");
}

fn click_on_the_info_icon() {
    let page = open_column_manager();
    let hand_off = named_switch(&page, HAND_OFF);
    expect_on(&hand_off, false);
    hand_off.get_by_test_id("toggle-card-info").click();
    expect_on(&hand_off, false);

    // A click on the words does change it, so the one before did nothing because of the icon.
    hand_off
        .locator(&format!("text={HAND_OFF}"))
        .first()
        .click();
    expect_on(&hand_off, true);
}
