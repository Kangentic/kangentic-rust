//! The screens as they are drawn first. `drawn(element)` of `scripts/port-record-page.ts` drew the originals.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_settings_panel::settings::app_settings_panel::{
    SettingsContent, global_only_tabs,
};
use kangentic_ui_settings_panel::settings::lazy_settings_panel::SettingsPanel;
use kangentic_ui_settings_panel::settings::settings_panel_shell::SettingsPanelShell;
use kangentic_ui_settings_panel::settings::settings_registry::settings_registry;
use kangentic_ui_settings_panel::settings::settings_search::{
    SettingsSearchProvider, compute_search_results,
};
use kangentic_ui_settings_panel::settings::settings_tabs::SettingsTab;
use kangentic_ui_settings_panel::settings::shared::SearchTabGroupHeader;

use super::drawing::{assert_alike, difference, draw, load};
use super::quiet_window::{Answers, quiet_app, quiet_app_with};
use super::settings_panel::{NamedTabs, PanelCase};
use super::settings_pieces::Piece;

/// The markup without what is numbered as it comes: the body of a group, and the help of a drag. The original
/// draws that help itself only after the first drawing, at the end.
pub fn same_ids(html: &str) -> String {
    let html = html
        .split_once("<div id=\"DndDescribedBy")
        .map_or(html, |(before, _)| before);
    let mut html = html.to_owned();
    for start in ["aria-controls=\"", " id=\"", "aria-describedby=\""] {
        if let Some(at) = html.find(start) {
            let from = at + start.len();
            let to = from + html[from..].find('"').expect("a closed value");
            html.replace_range(from..to, "numbered");
        }
    }
    html
}

#[test]
fn every_piece_of_the_settings_is_drawn_the_same() {
    let mut wrong = Vec::new();
    for (case, original) in load("settings-pieces") {
        let name: String = case.argument(0);
        let piece = name.clone();
        let port = draw(
            || quiet_app(Answers::default()),
            move || rsx! { Piece { name: piece.clone() } },
        );
        let difference = difference(&same_ids(&port), &same_ids(&original));
        wrong.extend(difference.map(|difference| format!("{name}, {difference}")));
    }
    assert_alike(&wrong);
}

#[test]
fn the_settings_panel_is_drawn_the_same() {
    let mut wrong = Vec::new();
    for (case, original) in load("settings-panel") {
        let shown: PanelCase = case.argument(0);
        let name = format!("{shown:?}");
        let app = move || {
            let app = quiet_app_with(Answers::default(), Rc::new(NamedTabs));
            shown.clone().fill(&app);
            app
        };
        let port = draw(app, || rsx! { SettingsPanel {} });
        let difference = difference(&port, &original);
        wrong.extend(difference.map(|difference| format!("{name}, {difference}")));
    }
    assert_alike(&wrong);
}

/// The panel while somebody searches, put together as `searched` of `fixtures/record/settings-panel.tsx` does.
#[component]
fn Searched(query: String, has_project: bool) -> Element {
    let tabs = if has_project {
        SettingsTab::ALL
    } else {
        global_only_tabs()
    };
    let registry = settings_registry().filter(|setting| tabs.contains(&setting.tab));
    let results = compute_search_results(&query, registry);
    let counts = results.tab_match_counts;
    let matching_tabs: Vec<SettingsTab> = tabs
        .iter()
        .copied()
        .filter(|tab| counts.get(tab).is_some_and(|count| *count > 0))
        .collect();
    let navigate_to_tab = use_callback(|_| {});
    rsx! {
        SettingsPanelShell {
            onclose: |()| {},
            tabs,
            active_tab: tabs[0],
            ontabchange: |_| {},
            search_query: query.clone(),
            onsearchchange: |_| {},
            tab_match_counts: counts,
            is_searching: true,
            SettingsSearchProvider { query: query.clone(), matching_ids: results.matching_ids,
                SettingsContent {
                    active_tab: tabs[0],
                    is_searching: true,
                    search_query: query,
                    matching_tabs,
                    navigate_to_tab,
                    shells: Rc::default(),
                    fonts: Rc::default(),
                }
            }
        }
    }
}

#[test]
fn the_settings_panel_is_drawn_the_same_while_somebody_searches() {
    let opened: Vec<PanelCase> = load("settings-panel")
        .map(|(case, _)| case.argument(0))
        .collect();
    let mut wrong = Vec::new();
    for (case, original) in load("settings-panel-search") {
        let (query, has_project): (String, bool) = (case.argument(0), case.argument(1));
        let name = format!("{query}, {has_project}");
        // The first has a project, and the second none.
        let shown = opened[usize::from(!has_project)].clone();
        let app = move || {
            let app = quiet_app_with(Answers::default(), Rc::new(NamedTabs));
            shown.clone().fill(&app);
            app
        };
        let port = draw(
            app,
            move || rsx! { Searched { query: query.clone(), has_project } },
        );
        let difference = difference(&port, &original);
        wrong.extend(difference.map(|difference| format!("{name}, {difference}")));
    }
    assert_alike(&wrong);
}

#[test]
fn the_heading_of_what_a_search_found_is_drawn_the_same() {
    let mut wrong = Vec::new();
    for (case, original) in load("settings-group-heading") {
        let (id, first): (String, bool) = (case.argument(0), case.argument(1));
        let tab = SettingsTab::from_id(&id).expect("a tab");
        let port = draw(
            || quiet_app(Answers::default()),
            move || rsx! { SearchTabGroupHeader { tab, first } },
        );
        let difference = difference(&port, &original);
        wrong.extend(difference.map(|difference| format!("{id}, {difference}")));
    }
    assert_alike(&wrong);
}
