//! The screens as they are drawn first. `drawn(element)` of `scripts/port-record-page.ts` drew the originals.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::Case;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_settings_panel::app::{StatsAccountsApp, use_stats_accounts_app_provider};
use kangentic_ui_settings_panel::settings::app_settings_panel::{SettingsContent, global_only_tabs};
use kangentic_ui_settings_panel::settings::lazy_settings_panel::SettingsPanel;
use kangentic_ui_settings_panel::settings::settings_panel_shell::SettingsPanelShell;
use kangentic_ui_settings_panel::settings::settings_registry::settings_registry;
use kangentic_ui_settings_panel::settings::settings_search::{
    SettingsSearchProvider, compute_search_results,
};
use kangentic_ui_settings_panel::settings::settings_tabs::SettingsTab;
use kangentic_ui_settings_panel::settings::shared::SearchTabGroupHeader;
use kangentic_ui_settings_panel::stats::lazy_stats_dashboard::StatsDashboardSkeleton;
use kangentic_ui_settings_panel::stats::stats_dashboard_body::StatsDashboardBody;

use super::dashboard::DashboardCase;
use super::pieces::pieces;
use super::quiet_window::{Answers, quiet_app, quiet_app_with};
use super::settings_panel::{NamedTabs, PanelCase};
use super::settings_pieces::Piece;
use serde::Deserialize;

/// Each case of a recording, and the markup the original drew for it.
pub fn load(recording: &str) -> impl Iterator<Item = (Case, String)> {
    #[derive(Deserialize)]
    struct Drawn {
        output: String,
    }
    #[derive(Deserialize)]
    struct Recording {
        cases: Vec<Drawn>,
    }
    let folder = env!("CARGO_MANIFEST_DIR");
    let file = format!("{folder}/fixtures/{recording}.json");
    let text = std::fs::read_to_string(file).expect("the recording");
    let drawn: Recording = serde_json::from_str(&text).expect("a recording of markup");
    let drawn = drawn.cases.into_iter().map(|case| case.output);
    kangentic_port_fixtures::load(folder, recording)
        .into_iter()
        .zip(drawn)
}

type MakeApp = Rc<dyn Fn() -> StatsAccountsApp>;
type Show = Rc<dyn Fn() -> Element>;

#[derive(Clone, Props)]
struct RootProps {
    app: MakeApp,
    show: Show,
}

impl PartialEq for RootProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Root(RootProps { app, show }: RootProps) -> Element {
    use_stats_accounts_app_provider(|| app());
    show()
}

/// The first drawing of a screen in this app.
pub fn draw(app: impl Fn() -> StatsAccountsApp + 'static, show: impl Fn() -> Element + 'static) -> String {
    let app: MakeApp = Rc::new(app);
    let show: Show = Rc::new(show);
    let mut page = VirtualDom::new_with_props(Root, RootProps { app, show });
    page.rebuild_in_place();
    dioxus_ssr::render(&page)
}

/// Where the two first differ, with what stands before it.
pub fn difference(port: &str, original: &str) -> Option<String> {
    let (port, original) = (pieces(port), pieces(original));
    let count = port.len().max(original.len());
    let at = (0..count).find(|index| port.get(*index) != original.get(*index))?;
    let show = |pieces: &[String]| {
        let end = pieces.len().min(at + 3);
        pieces[at.saturating_sub(2).min(end)..end].join("\n    ")
    };
    Some(format!(
        "piece {at} of {}:\n  port\n    {}\n  original\n    {}",
        original.len(),
        show(&port),
        show(&original)
    ))
}

pub fn assert_alike(wrong: &[String]) {
    assert!(wrong.is_empty(), "{} differ\n{}", wrong.len(), wrong.join("\n\n"));
}

/// How long ago each project was used, told from today. The original told it from the moment of the numbers, where
/// the recording holds its clock. The table reads the computer's own.
fn told_today(original: &str, shown: &DashboardCase) -> String {
    let mut text = original.to_owned();
    let Some(payload) = &shown.payload else {
        return text;
    };
    let projects = payload.per_project.iter().flatten();
    for moment in projects.filter_map(|project| project.last_active_ms) {
        let clocks = [LocalTime::at(payload.generated_at_ms.get()), LocalTime::now()];
        let [then, today] = clocks.map(|clock| clock.format_relative_time(moment.get()));
        text = text.replace(&format!(">{then}<"), &format!(">{today}<"));
    }
    text
}

#[test]
fn the_dashboard_is_drawn_the_same() {
    let mut wrong = Vec::new();
    for (case, original) in load("dashboard-body") {
        let shown: DashboardCase = case.argument(0);
        let name = shown.name.clone();
        let original = told_today(&original, &shown);
        let app = move || {
            let app = quiet_app(Answers::default());
            shown.clone().fill(&app);
            app
        };
        let port = draw(app, || rsx! { StatsDashboardBody {} });
        let difference = difference(&port, &original);
        wrong.extend(difference.map(|difference| format!("{name}, {difference}")));
    }
    let skeleton = draw(
        || quiet_app(Answers::default()),
        || rsx! { StatsDashboardSkeleton {} },
    );
    for (_, original) in load("dashboard-skeleton") {
        wrong.extend(difference(&skeleton, &original));
    }
    assert_alike(&wrong);
}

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
    let opened: Vec<PanelCase> = load("settings-panel").map(|(case, _)| case.argument(0)).collect();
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
