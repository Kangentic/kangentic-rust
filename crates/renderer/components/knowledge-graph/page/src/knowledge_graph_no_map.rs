//! What stands in for the map while there is none: `KnowledgeGraphNoMap.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{KnowledgeGraphBuildProgress, KnowledgeGraphIndexSummary};
use kangentic_ui_hooks::knowledge_graph_support::knowledge_graph_unavailable_tag;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{BRAIN, FUNNEL, LOADER_CIRCLE};
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::settings_card::{
    CardSourceList, CardStatusRow, CardTile, SettingsCard,
};

use crate::app::use_knowledge_graph_app;
use crate::panel::index_panel_lines::build_progress_row;
use crate::panel::panel_card::{CARD_CLASS, GroupLabel, OpenSettingsButton, SectionHeader};
use crate::panel::use_index_source_lines::use_index_source_lines;

/// Why there is no map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoMapMode {
    /// The Knowledge Graph is switched off.
    Off,
    /// It is on, and has no map yet.
    Pending,
    /// Its model does not run on this computer.
    Unsupported,
}

/// The projects, in a card of their own.
#[component]
fn PendingScope(projects_picker: Element, collapsed: Signal<bool>) -> Element {
    let mut collapsed = collapsed;
    rsx! {
        div {
            "data-graph-chrome": "left",
            class: "pointer-events-none absolute bottom-3 left-3 top-3 z-10 flex flex-col",
            div {
                class: "pointer-events-auto flex max-h-full w-64 flex-col gap-3 overflow-y-auto",
                "data-testid": "knowledge-graph-no-map-panel",
                div { class: CARD_CLASS, "data-testid": "knowledge-graph-pending-scope",
                    SectionHeader {
                        icon: rsx! {
                            Icon { icon: FUNNEL, size: 13.0, "aria-hidden": "true" }
                        },
                        label: t!("Filter"),
                        collapsed: collapsed(),
                        ontoggle: move |()| collapsed.toggle(),
                        test_id: "knowledge-graph-filter-toggle",
                    }
                    if !collapsed() {
                        div { class: "px-3 pb-3",
                            GroupLabel {
                                label: t!("Projects"),
                                hint: t!("Which projects the map shows and a question is asked across. Starts on the open project."),
                            }
                            {projects_picker}
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn KnowledgeGraphNoMap(
    mode: NoMapMode,
    /// The first build runs. Without it nothing is indexed.
    building: bool,
    build_progress: Option<KnowledgeGraphBuildProgress>,
    index: KnowledgeGraphIndexSummary,
    projects_picker: Option<Element>,
    onopensettings: Option<EventHandler<()>>,
) -> Element {
    // Kept while another mode has no projects to show.
    let filter_collapsed = use_signal(|| false);
    let picker = projects_picker.filter(|_| mode == NoMapMode::Pending);
    let has_picker = picker.is_some();
    rsx! {
        div { class: "relative flex-1 min-h-0", "data-testid": "knowledge-graph-body",
            if let Some(projects_picker) = picker {
                PendingScope { projects_picker, collapsed: filter_collapsed }
            }
            div { class: "absolute inset-0 overflow-y-auto",
                div { class: "flex min-h-full items-center py-3",
                    div {
                        class: if has_picker { "ml-[max(280px,calc(50%_-_230px))] max-w-[calc(100%_-_292px)] w-[460px] flex-shrink-0 rounded-lg bg-surface-raised/80" } else { "mx-auto max-w-[calc(100%_-_32px)] w-[460px] flex-shrink-0 rounded-lg bg-surface-raised/80" },
                        "data-testid": "knowledge-graph-no-map",
                        match mode {
                            NoMapMode::Unsupported => rsx! {
                                UnsupportedCard {}
                            },
                            NoMapMode::Off => rsx! {
                                OffCard { onopensettings }
                            },
                            NoMapMode::Pending if building => rsx! {
                                BuildingCard { build_progress, index, onopensettings }
                            },
                            NoMapMode::Pending => rsx! {
                                SettingsCard {
                                    icon: rsx! {
                                        Icon { icon: BRAIN, size: 16.0 }
                                    },
                                    label: t!("No map yet"),
                                    description: t!("Nothing has been indexed for this project yet."),
                                    test_id: "knowledge-graph-empty-card",
                                }
                            },
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn UnsupportedCard() -> Element {
    let app = use_knowledge_graph_app();
    rsx! {
        SettingsCard {
            icon: rsx! {
                Icon { icon: BRAIN, size: 16.0 }
            },
            label: setting_props!("knowledgeGraph.enabled").label,
            description: t!("Places conversations by meaning, with a local model."),
            tag: knowledge_graph_unavailable_tag(),
            test_id: "knowledge-graph-unsupported-card",
            CardTile { test_id: "knowledge-graph-unsupported-why",
                p { class: "text-xs text-fg-secondary",
                    {app.computer.knowledge_graph_unsupported_line()}
                }
            }
        }
    }
}

#[component]
fn OffCard(onopensettings: Option<EventHandler<()>>) -> Element {
    rsx! {
        SettingsCard {
            icon: rsx! {
                Icon { icon: BRAIN, size: 16.0 }
            },
            label: setting_props!("knowledgeGraph.enabled").label,
            description: t!("Places conversations by meaning, with a local model."),
            tag: t!("Off"),
            test_id: "knowledge-graph-off-card",
            if let Some(onclick) = onopensettings {
                OpenSettingsButton { onclick, test_id: "knowledge-graph-off-settings" }
            } else {
                CardTile { test_id: "knowledge-graph-off-where",
                    p { class: "text-xs text-fg-secondary",
                        {t!("Turn it on in Settings > Knowledge Graph, in the main window.")}
                    }
                }
            }
        }
    }
}

/// How far the first build is and what the index holds.
#[component]
fn BuildingCard(
    build_progress: Option<KnowledgeGraphBuildProgress>,
    index: KnowledgeGraphIndexSummary,
    onopensettings: Option<EventHandler<()>>,
) -> Element {
    // Nothing builds with the Knowledge Graph off.
    let lines = use_index_source_lines(&index, true);
    let row = build_progress_row(build_progress.as_ref());
    rsx! {
        SettingsCard {
            icon: rsx! {
                Icon { icon: LOADER_CIRCLE, size: 16.0, class: "animate-spin" }
            },
            label: t!("Building the map"),
            description: t!("Once per project, in the background. Later updates take moments."),
            test_id: "knowledge-graph-building-card",
            CardStatusRow {
                label: row.label,
                value: row.value,
                percent: row.percent.get(),
                progress_label: t!("Map built"),
                test_id: "knowledge-graph-building-progress",
            }
            CardSourceList {
                read_only: true,
                lines,
                test_id: "knowledge-graph-building-sources",
            }
            if let Some(onclick) = onopensettings {
                OpenSettingsButton { onclick, test_id: "knowledge-graph-building-settings" }
            }
        }
    }
}
