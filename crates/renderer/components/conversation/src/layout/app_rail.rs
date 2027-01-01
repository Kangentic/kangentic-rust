//! The narrow column at the left edge, with one item for each page of the app: `AppRail.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::workflows::workflow_shown_state;
use kangentic_shared_types::{PopOutDescriptor, PopOutWorkflowsParams, WorkflowState};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::layout::app_chrome::{
    APP_RAIL_WIDTH_CLASS, BOARD_TOOLBAR_HEIGHT_PX, PANEL_FOOTER_HEIGHT_PX,
};
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    BRAIN, CHART_COLUMN, COMMAND, FOLDER, MEGAPHONE, SETTINGS, SQUARE_ACTIVITY,
};
use kangentic_ui_pop_out::use_pop_out::use_pop_out;
use kangentic_ui_stores::announcements::select_unread_announcement_count;
use kangentic_ui_stores::workflows::WorkflowsState;

use super::chrome_navigation::open_from_chrome;
use crate::app::use_layout_app;

/// The height and the room above of an item that lines up with what is beside the rail.
type Fit = (f64, u32);

const PROJECTS_FIT: Fit = (BOARD_TOOLBAR_HEIGHT_PX, 7);
const SETTINGS_FIT: Fit = (PANEL_FOOTER_HEIGHT_PX, 5);

#[component]
fn RailItem(
    name: String,
    icon: Element,
    aria_label: String,
    tip: String,
    tip_detail: Option<String>,
    /// The action whose shortcut the tip draws.
    keys: Option<String>,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    badge: Option<Element>,
    onpress: Callback<()>,
    onpoint: Option<Callback<()>>,
    test_id: &'static str,
    fit: Option<Fit>,
) -> Element {
    let room = if fit.is_some() { "" } else { "pt-1.5 pb-1" };
    let look = if active {
        "text-fg bg-surface-hover"
    } else {
        "text-fg-muted hover:text-fg-tertiary hover:bg-surface-hover/50"
    };
    rsx! {
        Tooltip {
            label: tip,
            detail: tip_detail,
            keys,
            prefers_right: true,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onpress(()),
                    onmouseenter: move |_| {
                        if let Some(point) = onpoint {
                            point(());
                        }
                    },
                    disabled,
                    "aria-label": aria_label.clone(),
                    "data-testid": test_id,
                    "data-active": if active { "true" } else { "false" },
                    class: "w-full flex-shrink-0 flex flex-col items-center gap-0.5 transition-colors disabled:opacity-40 disabled:pointer-events-none {room} {look}",
                    style: fit.map(|(height, above)| format!("height:{height}px;padding-top:{above}px")),
                    ..tip,
                    span { class: "relative flex",
                        {icon.clone()}
                        {badge.clone()}
                    }
                    span { class: "w-full truncate text-center text-[11px] font-medium leading-4", {name.clone()} }
                }
            },
        }
    }
}

#[component]
fn RailRule() -> Element {
    rsx! {
        div { class: "w-9 h-px my-0.5 flex-shrink-0 bg-edge", "aria-hidden": "true" }
    }
}

/// What the workflows want of the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkflowsTone {
    Attention,
    Working,
    Quiet,
}

impl WorkflowsTone {
    fn of(state: &WorkflowsState) -> Self {
        let mut is_running = false;
        for entry in state.entries.iter() {
            let shown = workflow_shown_state(&entry.summary);
            let runs = shown == WorkflowState::Running;
            if !runs && shown != WorkflowState::Paused {
                continue;
            }
            if !entry.summary.stalled_tasks.is_empty() {
                return Self::Attention;
            }
            is_running |= runs;
        }
        if is_running {
            Self::Working
        } else {
            Self::Quiet
        }
    }

    const fn look(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Attention => ("attention", Some("text-attention")),
            Self::Working => ("working", Some("text-active")),
            Self::Quiet => ("quiet", None),
        }
    }
}

#[component]
pub fn AppRail(
    projects_open: bool,
    projects_available: bool,
    ontoggleprojects: Callback<()>,
    onopensearch: Callback<()>,
    search_open: bool,
    ontogglecommandterminal: Callback<()>,
    command_terminal_open: bool,
) -> Element {
    let app = use_layout_app();
    let current_project = use_store(app.projects.store(), |projects| {
        projects.current_project.clone()
    });
    let command_terminal = app
        .elsewhere
        .use_command_terminal_control(command_terminal_open);
    let settings_open = use_store(app.configs.store(), |config| config.settings_open);
    let update_status = use_store(app.updater.store(), |updater| updater.status.clone());
    let updates_open = use_store(app.updater.store(), |updater| updater.page_open);
    let update_tip = app.elsewhere.use_update_state_tip(&update_status);
    let stats_open = use_store(app.usage.store(), |usage| usage.stats_open);
    let stats_pop_out = use_pop_out(&PopOutDescriptor::Stats {});
    let monitor_open = use_store(app.monitor.store(), |monitor| monitor.monitor_open);
    let monitor_pop_out = use_pop_out(&PopOutDescriptor::Monitor {});
    let graph_open = use_store(app.knowledge_graph.store(), |graph| graph.graph_open);
    let graph_pop_out = use_pop_out(&PopOutDescriptor::KnowledgeGraph {});
    let workflows_open = use_store(app.workflows_page.store(), |page| page.page_open);
    let workflows_pop_out = use_pop_out(&PopOutDescriptor::Workflows(
        PopOutWorkflowsParams::default(),
    ));
    let workflows_tone = use_store(&app.workflows, WorkflowsTone::of);
    let announcements_open = use_store(app.announcements.store(), |news| news.page_open);
    let unread = use_store(app.announcements.store(), |news| {
        select_unread_announcement_count(&news.history)
    });

    // A page in a window of its own does not show here.
    let monitor_showing = monitor_open && !monitor_pop_out.is_open;
    let graph_showing = graph_open && !graph_pop_out.is_open;
    let stats_showing = stats_open && !stats_pop_out.is_open;
    let workflows_showing = workflows_open && !workflows_pop_out.is_open;
    let view_showing = monitor_showing
        || graph_showing
        || stats_showing
        || workflows_showing
        || announcements_open
        || updates_open;
    let lit = |showing: bool| showing && !settings_open;

    let press_projects = {
        let app = app.clone();
        use_callback(move |()| {
            let left_settings = app.configs.leave_settings();
            if !view_showing && !left_settings {
                ontoggleprojects(());
                return;
            }
            app.monitor.close();
            app.knowledge_graph.close();
            app.usage.close();
            app.workflows_page.close();
            app.announcements.set(|news| news.close_page());
            app.updater.set(|updater| updater.close_page());
        })
    };
    let press_settings = {
        let (app, project) = (app.clone(), current_project.clone());
        use_callback(move |()| {
            if settings_open {
                app.configs.set_settings_open(false);
            } else if let Some(project) = &project {
                app.configs
                    .open_project_settings(&project.path, &project.name, None);
            } else {
                app.configs.set_settings_open(true);
            }
        })
    };
    let press_search = {
        let app = app.clone();
        use_callback(move |()| open_from_chrome(&app.configs, search_open, || onopensearch(())))
    };
    let press_monitor = {
        let (app, pop_out) = (app.clone(), monitor_pop_out.clone());
        use_callback(move |()| {
            open_from_chrome(&app.configs, monitor_showing, || {
                if pop_out.is_open {
                    pop_out.focus();
                } else {
                    app.monitor.toggle();
                }
            });
        })
    };
    let press_graph = {
        let (app, pop_out) = (app.clone(), graph_pop_out.clone());
        use_callback(move |()| {
            open_from_chrome(&app.configs, graph_showing, || {
                if pop_out.is_open {
                    pop_out.focus();
                } else {
                    let project_id = current_project.as_ref().map(|project| project.id.as_str());
                    app.knowledge_graph.toggle(project_id);
                }
            });
        })
    };
    let press_stats = {
        let (app, pop_out) = (app.clone(), stats_pop_out.clone());
        use_callback(move |()| {
            open_from_chrome(&app.configs, stats_showing, || {
                if pop_out.is_open {
                    pop_out.focus();
                } else {
                    app.usage.toggle();
                }
            });
        })
    };
    let press_workflows = {
        let (app, pop_out) = (app.clone(), workflows_pop_out.clone());
        use_callback(move |()| {
            open_from_chrome(&app.configs, workflows_showing, || {
                if pop_out.is_open {
                    pop_out.focus();
                } else {
                    app.workflows_page.toggle_from_rail();
                }
            });
        })
    };
    let press_updates = {
        let app = app.clone();
        use_callback(move |()| {
            open_from_chrome(&app.configs, updates_open, || {
                app.updater.set(|updater| updater.toggle_page());
            });
        })
    };
    let press_news = {
        let app = app.clone();
        use_callback(move |()| {
            open_from_chrome(&app.configs, announcements_open, || {
                app.announcements.set(|news| news.toggle_page());
            });
        })
    };
    // What a page needs is fetched while the pointer is still on its way.
    let point_at_graph = {
        let app = app.clone();
        use_callback(move |()| app.elsewhere.warm_knowledge_graph())
    };
    let point_at_stats = {
        let app = app.clone();
        use_callback(move |()| {
            app.usage.prefetch();
            app.elsewhere.warm_stats_dashboard();
        })
    };

    let back_to_board = view_showing || settings_open;
    let projects_tip = if back_to_board {
        t!("Back to the board")
    } else if projects_open {
        t!("Hide projects")
    } else {
        t!("Show projects")
    };
    let keys_of = |is_popped_out: bool, action: &str| (!is_popped_out).then(|| action.to_owned());
    let (tone, tone_class) = workflows_tone.look();
    let phase = update_status.phase;
    let wants_update = app.elsewhere.update_needs_attention(phase) && !updates_open;
    rsx! {
        nav {
            class: "{APP_RAIL_WIDTH_CLASS} flex-shrink-0 min-h-0 flex flex-col items-center gap-1.5 [@media(max-height:639px)]:gap-0.5 overflow-y-auto overflow-x-hidden [scrollbar-width:none] bg-surface border-r border-edge select-none",
            "aria-label": t!("App features"),
            "data-testid": "app-rail",
            RailItem {
                name: t!("Projects", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! { Icon { icon: FOLDER, size: 20.0 } },
                aria_label: t!("Projects"),
                tip: projects_tip,
                keys: keys_of(back_to_board, "view.toggleSidebar"),
                active: lit(!view_showing),
                disabled: !projects_available && !back_to_board,
                onpress: press_projects,
                test_id: "app-rail-projects",
                fit: PROJECTS_FIT,
            }
            RailItem {
                name: t!("Find", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! { Icon { icon: COMMAND, size: 20.0 } },
                aria_label: t!("Quick Find"),
                tip: t!("Quick Find"),
                keys: "search.togglePalette",
                active: search_open,
                onpress: press_search,
                test_id: "open-search-button",
            }
            RailItem {
                name: t!("Terminal", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: app.elsewhere.command_terminal_control_mark(&command_terminal, 20.0, "app-rail-command-terminal"),
                aria_label: t!("Command Terminal"),
                tip: command_terminal.tip,
                keys: command_terminal.keys,
                active: lit(command_terminal_open),
                onpress: ontogglecommandterminal,
                test_id: "app-rail-command-terminal",
            }
            RailRule {}
            RailItem {
                name: t!("Monitor", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! { Icon { icon: SQUARE_ACTIVITY, size: 20.0 } },
                aria_label: t!("Agent Monitor"),
                tip: if monitor_pop_out.is_open { t!("Focus agent monitor window") } else { t!("Agent Monitor") },
                keys: keys_of(monitor_pop_out.is_open, "monitor.toggle"),
                active: lit(monitor_showing),
                onpress: press_monitor,
                test_id: "agent-monitor-button",
            }
            RailItem {
                name: t!("Graph", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! { Icon { icon: BRAIN, size: 20.0 } },
                aria_label: t!("Knowledge Graph"),
                tip: if graph_pop_out.is_open { t!("Focus Knowledge Graph window") } else { t!("Knowledge Graph") },
                keys: keys_of(graph_pop_out.is_open, "knowledgeGraph.toggle"),
                active: lit(graph_showing),
                onpress: press_graph,
                onpoint: point_at_graph,
                test_id: "knowledge-graph-button",
            }
            RailItem {
                name: t!("Usage", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! { Icon { icon: CHART_COLUMN, size: 20.0 } },
                aria_label: t!("Usage Stats"),
                tip: if stats_pop_out.is_open { t!("Focus usage stats window") } else { t!("Usage Stats") },
                keys: keys_of(stats_pop_out.is_open, "stats.toggle"),
                active: lit(stats_showing),
                onpress: press_stats,
                onpoint: point_at_stats,
                test_id: "usage-stats-button",
            }
            RailItem {
                name: t!("Workflows", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! {
                    ActivityMark {
                        mark: if workflows_tone == WorkflowsTone::Working { ActivityMarkName::WorkflowWorking } else { ActivityMarkName::WorkflowIdle },
                        size: 20.0,
                        class: tone_class.map(str::to_owned),
                        "data-testid": "app-rail-workflows-mark",
                        "data-tone": tone,
                    }
                },
                aria_label: t!("Workflows"),
                tip: if workflows_pop_out.is_open { t!("Focus workflows window") } else { t!("Workflows") },
                keys: keys_of(workflows_pop_out.is_open, "view.toggleWorkflows"),
                active: lit(workflows_showing),
                onpress: press_workflows,
                test_id: "app-rail-workflows",
            }
            div { class: "flex-1 min-h-0" }
            RailItem {
                name: t!("Update", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! {
                    IconSlot {
                        size: 20.0,
                        class: if wants_update { "text-accent-fg" } else { "" },
                        "data-testid": "update-state-icon",
                        "data-phase": phase.as_str(),
                        {app.elsewhere.update_state_icon(phase, 20.0)}
                    }
                },
                aria_label: t!("Updates"),
                tip: update_tip,
                active: lit(updates_open),
                onpress: press_updates,
                test_id: "update-available-button",
            }
            RailItem {
                name: t!("News", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! { Icon { icon: MEGAPHONE, size: 20.0 } },
                aria_label: t!("Announcements"),
                tip: t!("Announcements"),
                tip_detail: (unread > 0)
                    .then(|| {
                        t!(
                            "{unreadAnnouncements, plural, one {# unread} other {# unread}}",
                            unreadAnnouncements = unread
                        )
                    }),
                active: lit(announcements_open),
                onpress: press_news,
                test_id: "announcements-button",
                badge: (unread > 0)
                    .then(|| rsx! {
                        span {
                            class: "absolute -top-1 -right-1.5 flex pointer-events-none",
                            "aria-hidden": "true",
                            "data-testid": "announcements-unread-badge",
                            CountBadge { count: unread, variant: CountBadgeVariant::Solid, size: CountBadgeSize::Xs }
                        }
                    }),
            }
            RailRule {}
            RailItem {
                name: t!("Settings", context: "app rail item: one word, at most 9 letters or 5 CJK characters"),
                icon: rsx! { Icon { icon: SETTINGS, size: 20.0 } },
                aria_label: t!("Settings"),
                tip: if settings_open { t!("Close settings") } else { t!("Open settings") },
                keys: "settings.toggle",
                active: settings_open,
                onpress: press_settings,
                test_id: "settings-button",
                fit: SETTINGS_FIT,
            }
        }
    }
}
