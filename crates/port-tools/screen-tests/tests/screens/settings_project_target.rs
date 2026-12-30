//! Which project the settings edit. The switcher in the panel picks one, and the board stays on its own. What is changed has to land in
//! the project that was picked, and not in that of the board.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded, open_settings};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Settings panel project target > the Agent tab reads and writes the project picked in the switcher, not the board project",
        agent_tab_follows,
    ),
    (
        "Settings panel project target > an agent change keeps its permission mode on its own project when the switcher moves during the write",
        moved_during_the_write,
    ),
    (
        "Settings panel project target > a setSettingsOpen(true) entry point edits and persists the board project overrides",
        opened_without_a_project,
    ),
    (
        "Settings panel project target > a project that opens while the panel is already up with no target becomes its target",
        project_opens_later,
    ),
    (
        "Settings panel project target > a saved default model survives a board project switch away and back",
        survives_a_switch,
    ),
    (
        "Settings panel project target > the General tab shows the location of the project picked in the switcher, not the board project",
        general_tab_follows,
    ),
    (
        "Settings panel project target > a target that matches no project row hides the General location card instead of showing the board project",
        unknown_project_in_general,
    ),
    (
        "Settings panel project target > a target that matches no project row disables the Agent defaults instead of showing the board project",
        unknown_project_in_agent,
    ),
]);

struct Project {
    id: &'static str,
    path: &'static str,
}

/// The project of the board.
const ALPHA: Project = Project {
    id: "proj-settings-target-a",
    path: "/mock/target-alpha",
};
const BETA: Project = Project {
    id: "proj-settings-target-b",
    path: "/mock/target-beta",
};
/// A folder that is no project.
const UNKNOWN: &str = "/mock/not-registered";

struct App {
    page: Page,
    model: Locator,
    effort: Locator,
    agent: Locator,
    location: Locator,
}

impl App {
    /// Both projects are there. The board has the first one open, or none.
    #[track_caller]
    fn open(has_board: bool) -> Self {
        let board = if has_board {
            json!(ALPHA.id)
        } else {
            Value::Null
        };
        let page = launch_seeded(&fill(
            include_str!("seeds/settings_project_target.js"),
            &[("BOARD", &board.to_string())],
        ));
        let input = |id: &str| page.locator(&format!(r#"input[data-testid="{id}"]"#));
        let app = Self {
            model: input("project-default-model"),
            effort: input("project-default-effort"),
            agent: input("project-default-agent"),
            location: page.get_by_test_id("project-location-path"),
            page: page.clone(),
        };
        if has_board {
            app.wait_for_lanes();
        } else {
            page.get_by_test_id(&format!("project-row-{}", ALPHA.id))
                .wait_visible(15_000);
            page.get_by_test_id("settings-button").wait_visible(15_000);
        }
        poll(|| app.board()).to_be(board);
        app
    }

    #[track_caller]
    fn wait_for_lanes(&self) {
        self.page
            .locator(r#"[data-swimlane-name="To Do"]"#)
            .wait_visible(15_000);
    }

    /// The id of the project on the board.
    #[track_caller]
    fn board(&self) -> Value {
        self.page
            .evaluate("() => window.__zustandStores.project.getState().currentProject?.id ?? null")
    }

    /// The path of the project that the settings edit, and the tab they are on.
    #[track_caller]
    fn target(&self) -> Value {
        self.page.evaluate(
            "() => {
              const { projectSettingsPath, lastSettingsTab } = window.__zustandStores.config.getState();
              return { path: projectSettingsPath, tab: lastSettingsTab };
            }",
        )
    }

    /// The agent, the model and the effort that the core has for a project.
    #[track_caller]
    fn defaults(&self, project: &Project) -> Value {
        self.page.evaluate_with(
            "async (id) => {
              const row = (await window.electronAPI.projects.list()).find((project) => project.id === id);
              return row ? [row.default_agent, row.default_model, row.default_effort] : null;
            }",
            project.id,
        )
    }

    /// The settings of its own that a project has.
    #[track_caller]
    fn saved(&self, project: &Project) -> Value {
        self.page.evaluate_with(
            "async (path) => window.electronAPI.config.getProjectOverridesByPath(path)",
            project.path,
        )
    }

    #[track_caller]
    fn permission(&self, project: &Project) -> Value {
        self.saved(project)["agent"]["permissionMode"].take()
    }

    #[track_caller]
    fn refresh(&self, project: &Project) -> Value {
        self.saved(project)["git"]["prAutoRefresh"].take()
    }

    #[track_caller]
    fn open_tab(&self, name: &str, shown: &Locator) {
        open_settings(&self.page);
        self.page
            .get_by_role(&Role::exactly("button", name))
            .click();
        expect(shown).timeout(3_000).to_be_visible();
    }

    #[track_caller]
    fn open_agent_tab(&self) {
        self.open_tab("Agent", &self.model);
    }

    /// Picks another project in the panel.
    #[track_caller]
    fn switch_to(&self, project: &Project) {
        self.page
            .get_by_test_id("settings-project-switcher")
            .select_option(project.path);
    }

    /// Two claims.
    #[track_caller]
    fn expect_defaults_shown(&self, model: &str, effort: &str) {
        expect(&self.model).to_have_value(model);
        expect(&self.effort).to_have_value(effort);
    }

    #[track_caller]
    fn pick_model(&self, model: &str) {
        self.model.click();
        let menu = self.page.get_by_test_id("project-default-model-menu");
        expect(&menu).timeout(3_000).to_be_visible();
        menu.locator(&format!(r#"[data-model-option]:has-text("{model}")"#))
            .first()
            .click();
    }

    #[track_caller]
    fn pick_kimi(&self) {
        self.agent.click();
        self.page
            .get_by_test_id("project-default-agent-option-kimi")
            .click();
    }

    #[track_caller]
    fn switch_board_to(&self, project: &Project) {
        self.page
            .get_by_test_id(&format!("project-row-{}", project.id))
            .click();
        poll(|| self.board()).to_be(project.id);
        self.wait_for_lanes();
    }

    fn refresh_switch(&self) -> Locator {
        self.page
            .get_by_role(&Role::named("switch", "Auto-refresh PRs"))
    }

    /// The switch was saved for the project of the board, together with what that one had, and the other one is as before. Four claims.
    #[track_caller]
    fn expect_refresh_saved(&self) {
        poll(|| self.refresh(&ALPHA)).to_be(true);
        let saved = self.saved(&ALPHA);
        assert_eq!(saved["agent"]["permissionMode"], "plan");
        assert_eq!(saved["git"]["prBypassCountsAsReady"], true);
        assert_eq!(self.refresh(&BETA), true);
    }

    /// Sends the settings to a folder that is no project. The board and the panel stay. Three claims.
    #[track_caller]
    fn target_unknown(&self, tab: &str) {
        self.page.evaluate_with(
            "([path, tab]) => {
              window.__zustandStores.config.getState().openProjectSettings(path, 'Gone', tab);
            }",
            [UNKNOWN, tab],
        );
        poll(|| self.target()).to_be(json!({ "path": UNKNOWN, "tab": tab }));
        expect(&self.page.get_by_test_id("settings-panel")).to_be_visible();
        assert_eq!(self.board(), ALPHA.id);
    }
}

fn agent_tab_follows() {
    let app = App::open(true);
    app.open_agent_tab();
    app.expect_defaults_shown("opus", "high");
    app.switch_to(&BETA);
    app.expect_defaults_shown("sonnet", "low");
    assert_eq!(app.board(), ALPHA.id);

    app.pick_model("haiku");
    expect(&app.model).to_have_value("haiku");
    poll(|| app.defaults(&BETA)[1].take()).to_be("haiku");
    assert_eq!(app.defaults(&ALPHA)[1], "opus");
    app.switch_to(&ALPHA);
    app.expect_defaults_shown("opus", "high");

    // Another agent changes the row and the permission, both of the same project.
    app.switch_to(&BETA);
    expect(&app.model).to_have_value("haiku");
    app.pick_kimi();
    poll(|| app.defaults(&BETA)).to_be(json!(["kimi", null, null]));
    poll(|| app.permission(&BETA)).to_be("default");
    assert_eq!(app.defaults(&ALPHA), json!(["claude", "opus", "high"]));
    assert_eq!(app.permission(&ALPHA), "plan");
}

/// The agent is saved first and its permission after it. Somebody can pick another project between the two.
fn moved_during_the_write() {
    let app = App::open(true);
    app.open_agent_tab();
    app.switch_to(&BETA);
    expect(&app.model).to_have_value("sonnet");

    app.page.evaluate(
        "() => {
          const { projects } = window.electronAPI;
          const save = projects.setDefaultAgent;
          const gate = new Promise((resolve) => { window.__releaseAgent = resolve; });
          projects.setDefaultAgent = async (...values) => {
            window.__isAgentHeld = true;
            await gate;
            return save.call(projects, ...values);
          };
        }",
    );
    app.pick_kimi();
    poll(|| app.page.evaluate("() => window.__isAgentHeld === true")).to_be(true);
    app.switch_to(&ALPHA);
    expect(&app.model).to_have_value("opus");
    app.page.evaluate("() => { window.__releaseAgent(); }");

    poll(|| app.defaults(&BETA)[0].take()).to_be("kimi");
    poll(|| app.permission(&BETA)).to_be("default");
    let alpha = app.saved(&ALPHA);
    assert_eq!(alpha["agent"]["permissionMode"], "plan");
    assert_eq!(alpha["git"]["prAutoRefresh"], false);
    // The permission was added to what this project had, and not to what the other one has.
    assert_eq!(app.refresh(&BETA), true);
    assert_eq!(app.defaults(&ALPHA)[0], "claude");
}

/// A button of a notice, of the changes and of the graph opens the settings in this way, and names no project.
fn opened_without_a_project() {
    let app = App::open(true);
    app.page.evaluate(
        "() => {
          const { config } = window.__zustandStores;
          config.getState().setLastSettingsTab('git');
          config.getState().setSettingsOpen(true);
        }",
    );
    app.page
        .locator(r#"h2:has-text("Settings")"#)
        .wait_visible(3_000);
    // Off is what the project has, and not what the app has by itself.
    let switch = app.refresh_switch();
    expect(&switch).to_have_attribute("aria-checked", "false");
    switch.click();
    expect(&switch).to_have_attribute("aria-checked", "true");
    app.expect_refresh_saved();
}

/// The settings can be open before any project is. The core opens one by itself as the app starts.
fn project_opens_later() {
    let app = App::open(false);
    open_settings(&app.page);
    assert_eq!(app.board(), Value::Null);
    assert_eq!(app.target()["path"], Value::Null);

    app.page.evaluate_with(
        "(id) => { window.__mockFireProjectAutoOpened(id); }",
        ALPHA.id,
    );
    poll(|| app.board()).to_be(ALPHA.id);
    poll(|| app.target()["path"].take()).to_be(ALPHA.path);
    app.page
        .locator(r#"h2:has-text("Settings")"#)
        .wait_visible(3_000);

    app.page
        .get_by_role(&Role::exactly("button", "Git"))
        .click();
    let switch = app.refresh_switch();
    expect(&switch).to_have_attribute("aria-checked", "false");
    switch.click();
    app.expect_refresh_saved();
}

fn survives_a_switch() {
    let app = App::open(true);
    app.open_agent_tab();
    expect(&app.model).to_have_value("opus");
    app.pick_model("haiku");
    poll(|| app.defaults(&ALPHA)[1].take()).to_be("haiku");
    app.page.press("Escape");
    app.page
        .locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(3_000);

    app.switch_board_to(&BETA);
    app.switch_board_to(&ALPHA);
    let model = app.page.evaluate(
        "() => window.__zustandStores.project.getState().currentProject?.default_model ?? null",
    );
    assert_eq!(model, "haiku");
    app.open_agent_tab();
    expect(&app.model).to_have_value("haiku");
}

fn general_tab_follows() {
    let app = App::open(true);
    app.open_tab("General", &app.location);
    expect(&app.location).to_have_text(ALPHA.path);
    app.switch_to(&BETA);
    expect(&app.location).to_have_text(BETA.path);
    assert_eq!(app.board(), ALPHA.id);
    app.switch_to(&ALPHA);
    expect(&app.location).to_have_text(ALPHA.path);
}

fn unknown_project_in_general() {
    let app = App::open(true);
    app.open_tab("General", &app.location);
    expect(&app.location).to_have_text(ALPHA.path);
    app.target_unknown("general");

    expect(&app.location).to_have_count(0);
    expect(&app.page.get_by_test_id("project-location-move")).to_have_count(0);
    let panel = app.page.get_by_test_id("settings-panel");
    expect(&panel.get_by_text(ALPHA.path)).to_have_count(0);
}

/// A pick here would land on the project of the board.
fn unknown_project_in_agent() {
    let app = App::open(true);
    app.open_agent_tab();
    app.expect_defaults_shown("opus", "high");
    expect(&app.agent).to_be_enabled();
    app.target_unknown("agent");

    expect(&app.agent).to_be_disabled();
    app.expect_defaults_shown("", "");
    assert_eq!(app.defaults(&ALPHA), json!(["claude", "opus", "high"]));
}
