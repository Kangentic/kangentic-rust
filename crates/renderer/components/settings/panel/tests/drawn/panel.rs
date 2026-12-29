//! What somebody does in the settings panel itself: the searches of `tests/ui/settings-panel.spec.ts`, and a project
//! that is removed while its settings show. The second has no spec, so its cases are the sentences over that effect in
//! `SettingsPanel.tsx`.

use kangentic_shared_types::Project;
use kangentic_ui_settings_panel::app::StatsAccountsApp;
use serde_json::{Value, json};

use super::saving::Panel;

fn saved() -> Value {
    json!({ "ok": { "persisted": true } })
}

/// The spec's panel with `Alpha` open, on the first tab.
fn open() -> Panel {
    Panel::open_after(&saved(), |app| {
        fill(app, &["alpha"], Some("alpha"));
        target(app, Some("alpha"));
    })
}

fn path(id: &str) -> String {
    format!("/work/{id}")
}

fn project(id: &str) -> Project {
    let project = serde_json::from_value(json!({
        "id": id, "name": id, "path": path(id), "github_url": null, "default_agent": "claude",
        "default_model": null, "default_effort": null, "group_id": null, "position": 0, "last_opened": "",
        "created_at": "",
    }));
    project.expect("a project")
}

fn fill(app: &StatsAccountsApp, listed: &[&str], current: Option<&str>) {
    app.projects.store().set(|state| {
        let listed: Vec<_> = listed.iter().map(|id| project(id).into()).collect();
        state.projects = listed.into();
        state.current_project = current.map(|id| project(id).into());
        state.hydrated = true;
    });
}

fn target(app: &StatsAccountsApp, id: Option<&str>) {
    app.configs
        .set(|state| state.project_settings_path = id.map(path));
}

impl Panel {
    /// The panel writes its open tab down for the next time.
    fn open_tab(&self) -> String {
        let tab = self.app().configs.get().last_settings_tab.clone();
        tab.expect("an open tab")
    }

    /// How many tabs a search found something in. `None` while nobody searches.
    fn tabs_found(&self) -> Option<usize> {
        let html = self.html();
        let found = html.matches("settings-search-count-").count();
        let is_searching = found > 0 || html.contains("No settings found");
        is_searching.then_some(found)
    }

    fn change(&mut self, change: impl FnOnce(&StatsAccountsApp)) {
        let app = self.app();
        self.inside(|| change(&app));
    }

    fn target(&self) -> Option<String> {
        self.app().configs.get().project_settings_path.clone()
    }
}

#[test]
fn leaving_a_search_that_found_one_tab_stays_on_it() {
    let mut panel = open();
    assert_eq!(panel.open_tab(), "general");
    panel.search("font");
    assert_eq!(panel.tabs_found(), Some(1));
    assert_eq!(panel.open_tab(), "general");
    panel.search("");
    assert_eq!(panel.tabs_found(), None);
    assert_eq!(panel.open_tab(), "terminal");
}

#[test]
fn leaving_a_search_that_found_more_goes_back_to_the_tab_before() {
    let mut panel = open();
    panel.search("worktree");
    assert_eq!(panel.tabs_found(), Some(4));
    panel.search("");
    assert_eq!(panel.open_tab(), "general");
}

#[test]
fn a_search_for_nothing_but_spaces_is_none() {
    let mut panel = open();
    panel.search("  ");
    assert_eq!(panel.tabs_found(), None);
    panel.search("zzz");
    assert_eq!(panel.tabs_found(), Some(0));
}

/// Three of the four tabs that know the word are of a project, so with none open one is left, and the panel stays there.
#[test]
fn a_search_finds_no_setting_of_a_project_while_none_is_open() {
    let mut panel = Panel::open_after(&saved(), |app| fill(app, &["alpha"], None));
    assert_eq!(panel.open_tab(), "accounts");
    panel.search("worktree");
    assert_eq!(panel.tabs_found(), Some(1));
    panel.search("");
    assert_eq!(panel.open_tab(), "notifications");
}

/// The heading over what a tab has is a button that goes there and ends the search.
#[test]
fn a_heading_of_what_was_found_goes_to_its_tab() {
    let mut panel = open();
    let buttons = panel.search("worktree");
    // One ends the search, and there is one for each tab.
    assert_eq!(buttons.len(), 5);
    let mut went = Vec::new();
    for place in 0..buttons.len() {
        let mut panel = open();
        let buttons = panel.search("worktree");
        panel.click(buttons[place]);
        assert_eq!(panel.tabs_found(), None);
        went.push(panel.open_tab());
    }
    went.sort_unstable();
    assert_eq!(
        went,
        ["agent", "general", "general", "git", "notifications"]
    );
}

#[test]
fn a_project_that_is_removed_takes_its_tabs_along() {
    let mut panel = open();
    assert!(panel.html().contains("settings-tab-general"));
    // The list comes first, and the open project is still the one that is gone.
    panel.change(|app| fill(app, &[], Some("alpha")));
    assert_eq!(panel.target(), None);
    panel.change(|app| fill(app, &[], None));
    assert_eq!(panel.target(), None);
    assert!(!panel.html().contains("settings-tab-general"));
    assert_eq!(panel.open_tab(), "accounts");
}

#[test]
fn a_target_that_never_was_a_project_stays() {
    let mut panel = Panel::open_after(&saved(), |app| {
        fill(app, &["alpha"], None);
        target(app, Some("gone"));
    });
    panel.change(|app| fill(app, &[], None));
    assert_eq!(panel.target(), Some(path("gone")));
}

/// The original remembers the last one that was listed, and a target that is no project does not end that.
#[test]
fn a_project_is_let_go_after_another_target_too() {
    let mut panel = open();
    panel.change(|app| target(app, Some("gone")));
    panel.change(|app| fill(app, &["beta"], None));
    assert_eq!(panel.target(), Some(path("gone")));
    panel.change(|app| target(app, Some("alpha")));
    assert_eq!(panel.target(), None);
}
