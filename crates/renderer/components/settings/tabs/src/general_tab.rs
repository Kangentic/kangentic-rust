//! Where the project is on disk: `GeneralTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Project;
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FOLDER_INPUT, FOLDER_OPEN};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::settings_card::{CardRow, SettingsCard};
use kangentic_ui_settings_panel::settings::settings_tabs::SettingsTab;
use kangentic_ui_settings_panel::settings::shared::INPUT_CLASS;
use kangentic_ui_settings_panel::settings::use_settings_project::use_settings_project;
use kangentic_ui_stores::Shared;

use crate::app::use_settings_tabs_app;
use crate::fields::tile::{glyph, ids, tile};

#[component]
pub fn GeneralTab() -> Element {
    let configs = use_stats_accounts_app().configs.clone();
    let project = use_settings_project();
    let onrelocated = use_callback(move |updated: Shared<Project>| {
        configs.open_project_settings(
            &updated.path,
            &updated.name,
            Some(SettingsTab::General.as_str()),
        );
    });
    let relocation = use_settings_tabs_app()
        .open
        .use_project_relocation(onrelocated);
    rsx! {
        div { class: "space-y-4",
            if let Some(project) = project {
                SettingsCard {
                    icon: glyph(FOLDER_OPEN),
                    label: t!("Project"),
                    description: t!("Where this project lives on disk."),
                    search_ids: ids(["project.location"]),
                    {tile!(CardRow, "project.location", {
                        div { class: "flex items-center gap-2",
                            Tooltip {
                                label: project.path.clone(),
                                draw: {
                                    let path = project.path.clone();
                                    move |tip: Vec<Attribute>| rsx! {
                                        div {
                                            class: "{INPUT_CLASS} flex-1 min-w-0 truncate",
                                            "data-testid": "project-location-path",
                                            ..tip,
                                            {path.clone()}
                                        }
                                    }
                                },
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| relocation.request_move.call(project.clone()),
                                "data-testid": "project-location-move",
                                class: "flex-shrink-0 inline-flex items-center gap-2 px-3 py-1.5 text-xs rounded border border-edge-input text-fg-muted hover:text-fg hover:border-edge-hover transition-colors",
                                Icon { icon: FOLDER_INPUT, size: 14.0 }
                                span { {t!("Move...")} }
                            }
                        }
                    })}
                }
            }
            {relocation.dialog}
        }
    }
}
