use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;
use kangentic_shared_domain::js;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::FOLDER_OPEN;
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};

use super::app_settings_panel::{SettingsContent, global_only_tabs};
use super::settings_panel_shell::SettingsPanelShell;
use super::settings_registry::settings_registry;
use super::settings_search::{SettingsSearchProvider, compute_search_results};
use super::settings_tabs::SettingsTab;
use super::shared::{Select, SelectOption};
use crate::app::use_stats_accounts_app;

/// The tab somebody picked, and what the panel last saw in the store of the settings.
struct Picked {
    /// `None` for an id that is no tab.
    tab: Option<SettingsTab>,
    seen_project_path: Option<String>,
    seen_last_tab: Option<String>,
}

impl Picked {
    /// The panel opens on the tab it was asked for, then on the one that was last open.
    fn new(state: &ConfigState, has_project: bool, tabs: &[SettingsTab]) -> Self {
        let not_empty = |id: &&String| !id.is_empty();
        let asked = state
            .project_settings_initial_tab
            .as_ref()
            .filter(not_empty);
        let asked = asked.or_else(|| state.last_settings_tab.as_ref().filter(not_empty));
        let tab = match asked {
            Some(id) => SettingsTab::from_id(id),
            None if has_project => Some(SettingsTab::General),
            None => tabs.first().copied(),
        };
        Self {
            tab,
            seen_project_path: state.project_settings_path.clone(),
            seen_last_tab: state.last_settings_tab.clone(),
        }
    }

    /// The open tab. One that is not in the list gives way to the first.
    fn active(&self, tabs: &[SettingsTab]) -> SettingsTab {
        let picked = self.tab.filter(|tab| tabs.contains(tab));
        picked
            .or_else(|| tabs.first().copied())
            .unwrap_or(SettingsTab::General)
    }

    /// Follows what changed in the store while the panel was open.
    fn follow(
        &mut self,
        project_path: Option<&String>,
        initial_tab: Option<&String>,
        last_tab: Option<&String>,
        tabs: &[SettingsTab],
    ) {
        let listed =
            |id: Option<&String>| SettingsTab::from_id(id?).filter(|tab| tabs.contains(tab));
        // The original works out the open tab before both changes.
        let active = self.active(tabs);
        if project_path != self.seen_project_path.as_ref() {
            self.seen_project_path = project_path.cloned();
            self.tab = listed(initial_tab).or(self.tab);
        }
        if last_tab != self.seen_last_tab.as_ref() {
            let held_shown_tab = self.seen_last_tab.as_deref() == Some(active.as_str());
            self.seen_last_tab = last_tab.cloned();
            if held_shown_tab {
                self.tab = listed(last_tab).or(self.tab);
            }
        }
    }
}

/// The settings panel.
#[component]
pub fn SettingsPanel() -> Element {
    let app = use_stats_accounts_app();
    let configs = app.configs.clone();
    let project_path = use_store(configs.store(), |state| state.project_settings_path.clone());
    let initial_tab = use_store(configs.store(), |state| {
        state.project_settings_initial_tab.clone()
    });
    let last_tab = use_store(configs.store(), |state| state.last_settings_tab.clone());
    let current_project = use_store(app.projects.store(), |state| state.current_project.clone());
    let projects = use_store(app.projects.store(), |state| state.projects.clone());
    let hydrated = use_store(app.projects.store(), |state| state.hydrated);

    // Lets go of a project that was removed while its settings show.
    let registered_path = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    use_effect_on((hydrated, project_path.clone(), projects.clone()), {
        let configs = configs.clone();
        move |(hydrated, path, projects)| {
            let path = path.as_ref().filter(|path| *hydrated && !path.is_empty());
            let is_listed =
                path.is_some_and(|path| projects.iter().any(|project| project.path == *path));
            if path.is_none() || is_listed {
                *registered_path.borrow_mut() = path.cloned();
            } else if registered_path.borrow().as_ref() == path {
                *registered_path.borrow_mut() = None;
                configs.set(ConfigState::clear_project_settings_target);
            }
        }
    });

    let has_project =
        project_path.as_ref().is_some_and(|path| !path.is_empty()) || current_project.is_some();
    let tabs = if has_project {
        SettingsTab::ALL
    } else {
        global_only_tabs()
    };
    let picked = use_hook(|| Rc::new(RefCell::new(Picked::new(&configs.get(), has_project, tabs))));
    let redraw = use_hook(schedule_update);
    picked.borrow_mut().follow(
        project_path.as_ref(),
        initial_tab.as_ref(),
        last_tab.as_ref(),
        tabs,
    );
    let active_tab = picked.borrow().active(tabs);
    let pick = use_callback(move |tab| {
        picked.borrow_mut().tab = Some(tab);
        redraw();
    });
    let mut search_query = use_signal(String::new);

    // Opened with no project named, it shows the settings of the open one.
    use_effect_on(
        (
            project_path.clone(),
            current_project.clone(),
            projects.clone(),
            hydrated,
        ),
        {
            let configs = configs.clone();
            move |(_, current_project, projects, hydrated)| {
                let state = configs.get();
                let has_target = state
                    .project_settings_path
                    .as_ref()
                    .is_some_and(|path| !path.is_empty());
                let Some(project) = current_project
                    .as_ref()
                    .filter(|_| state.settings_open && !has_target)
                else {
                    return;
                };
                if !hydrated || projects.iter().any(|listed| listed.id == project.id) {
                    configs.open_project_settings(&project.path, &project.name, None);
                }
            }
        },
    );
    use_effect_on(active_tab, {
        let configs = configs.clone();
        move |tab: &SettingsTab| {
            configs.set(|state| state.set_last_settings_tab(tab.as_str()));
        }
    });

    let mut shells = use_signal(|| Rc::new(Vec::new()));
    let mut fonts = use_signal(|| Rc::new(Vec::new()));
    use_effect_on((), {
        let app = app.clone();
        move |()| {
            app.window.track_feature_used("settings");
            let life = Life::default();
            let screens = Screens::here();
            let (found_shells, found_fonts) =
                (app.window.available_shells(), app.window.available_fonts());
            screens.spawn({
                let life = life.clone();
                async move {
                    // Without an answer the lists stay empty, as in the original.
                    if let Ok(found) = found_shells.await
                        && !life.is_over()
                    {
                        shells.set(Rc::new(found));
                    }
                }
            });
            screens.spawn({
                let life = life.clone();
                async move {
                    if let Ok(found) = found_fonts.await
                        && !life.is_over()
                    {
                        fonts.set(Rc::new(found));
                    }
                }
            });
            if app.configs.get().agent_list.is_empty() {
                drop(app.configs.load_agent_list(None));
            }
            life.end_on_drop()
        }
    });

    let query = search_query();
    // Another language does not search again, as in the original. The next change of the query does.
    let results = use_memo_with((query.clone(), has_project), |(query, has_project)| {
        let tabs = if *has_project {
            SettingsTab::ALL
        } else {
            global_only_tabs()
        };
        let registry = settings_registry().filter(|setting| tabs.contains(&setting.tab));
        compute_search_results(query, registry)
    });
    let is_searching = !js::trim(&query).is_empty();
    let counts = Rc::clone(&results.tab_match_counts);
    let search = use_callback({
        let counts = Rc::clone(&counts);
        move |next: String| {
            // Leaving a search that found one tab stays on it.
            if next.is_empty()
                && !search_query.peek().is_empty()
                && let [tab] = counts.keys().copied().collect::<Vec<_>>()[..]
            {
                pick.call(tab);
            }
            search_query.set(next);
        }
    });
    let matching_tabs: Vec<SettingsTab> = tabs
        .iter()
        .copied()
        .filter(|tab| is_searching && counts.get(tab).is_some_and(|count| *count > 0))
        .collect();
    let navigate_to_tab = use_callback(move |tab| {
        search_query.set(String::new());
        pick.call(tab);
    });

    let shown_path = project_path
        .filter(|path| !path.is_empty())
        .or_else(|| current_project.map(|project| project.path.clone()));
    let project_switcher = (!projects.is_empty()).then(|| {
        let options = projects
            .iter()
            .map(|project| SelectOption::new(&project.path, &project.name))
            .collect::<Vec<_>>();
        let (configs, projects) = (configs.clone(), projects.clone());
        rsx! {
            Select {
                value: shown_path.unwrap_or_default(),
                options,
                onchange: move |path: String| {
                    if let Some(project) = projects.iter().find(|project| project.path == path) {
                        configs.open_project_settings(&project.path, &project.name, None);
                    }
                },
                "data-testid": "settings-project-switcher",
                class: "appearance-none bg-surface-hover border border-edge-input rounded pl-7 pr-7 py-1 text-sm text-fg-secondary cursor-pointer hover:border-edge-hover focus:outline-none focus:border-accent max-w-[200px] truncate",
                leading_icon: rsx! {
                    Icon {
                        icon: FOLDER_OPEN,
                        size: 14.0,
                        class: "absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-muted pointer-events-none",
                    }
                },
                chevron_size: 14.0,
                chevron_class: "right-2",
            }
        }
    });
    rsx! {
        SettingsPanelShell {
            onclose: move |()| configs.set_settings_open(false),
            project_switcher,
            tabs,
            active_tab,
            ontabchange: pick,
            search_query: query.clone(),
            onsearchchange: search,
            tab_match_counts: counts,
            is_searching,
            SettingsSearchProvider { query: query.clone(), matching_ids: Rc::clone(&results.matching_ids),
                SettingsContent {
                    active_tab,
                    is_searching,
                    search_query: query,
                    matching_tabs,
                    navigate_to_tab,
                    shells: shells(),
                    fonts: fonts(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(initial: Option<&str>, last: Option<&str>) -> ConfigState {
        ConfigState {
            project_settings_initial_tab: initial.map(str::to_owned),
            last_settings_tab: last.map(str::to_owned),
            ..ConfigState::default()
        }
    }

    #[test]
    fn it_opens_on_the_tab_it_was_asked_for() {
        let open = |initial, last, has_project| {
            let tabs = if has_project {
                SettingsTab::ALL
            } else {
                global_only_tabs()
            };
            Picked::new(&state(initial, last), has_project, tabs).active(tabs)
        };
        assert_eq!(open(Some("git"), Some("theme"), true), SettingsTab::Git);
        assert_eq!(open(None, Some("theme"), true), SettingsTab::Theme);
        assert_eq!(open(None, None, true), SettingsTab::General);
        assert_eq!(open(None, None, false), SettingsTab::Accounts);
        // A tab that is not in the list, or that never was one.
        assert_eq!(open(None, Some("git"), false), SettingsTab::Accounts);
        assert_eq!(
            open(Some("gone"), Some("theme"), true),
            SettingsTab::General
        );
    }

    #[test]
    fn it_follows_the_last_tab_only_while_it_shows_the_one_before() {
        let tabs = SettingsTab::ALL;
        let text = |text: &str| Some(text.to_owned());
        let mut picked = Picked::new(&state(None, Some("theme")), true, tabs);
        picked.follow(None, None, text("git").as_ref(), tabs);
        assert_eq!(picked.active(tabs), SettingsTab::Git);
        // Somebody picked a tab, and the store hears of it after the drawing.
        picked.tab = Some(SettingsTab::Agent);
        picked.follow(None, None, text("git").as_ref(), tabs);
        assert_eq!(picked.active(tabs), SettingsTab::Agent);
        picked.follow(None, None, text("agent").as_ref(), tabs);
        assert_eq!(picked.active(tabs), SettingsTab::Agent);
        // Another project comes with a tab of its own.
        picked.follow(
            text("/a").as_ref(),
            text("browser").as_ref(),
            text("agent").as_ref(),
            tabs,
        );
        assert_eq!(picked.active(tabs), SettingsTab::Browser);
    }

    /// The store hears of each tab only after it was drawn, so an older one can come in after a quick click.
    #[test]
    fn a_tab_just_picked_stays_when_the_store_tells_of_another_one() {
        let tabs = SettingsTab::ALL;
        let text = |text: &str| Some(text.to_owned());
        let mut picked = Picked::new(&state(None, Some("theme")), true, tabs);
        picked.tab = Some(SettingsTab::Agent);
        picked.follow(None, None, text("general").as_ref(), tabs);
        assert_eq!(picked.active(tabs), SettingsTab::Agent);
        // Once the store tells of the tab that shows, the panel goes along with it again.
        picked.follow(None, None, text("agent").as_ref(), tabs);
        picked.follow(None, None, text("git").as_ref(), tabs);
        assert_eq!(picked.active(tabs), SettingsTab::Git);
    }
}
