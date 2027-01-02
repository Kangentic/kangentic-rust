//! The toolbar over the board and the backlog.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::controls::segmented_control::{
    SegmentedControl, SegmentedControlGround, SegmentedControlOption,
};
use kangentic_ui_common::layout::app_chrome::BOARD_TOOLBAR_HEIGHT_PX;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarSearchFilter;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{COLUMNS_3, LIST_TODO, PLUS, SETTINGS_2};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::screen::{BOARD, use_effect_on, use_shown};
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::board_page::use_board_page;
use crate::toolbar::command_terminal_split_button::CommandTerminalSplitButton;
use crate::toolbar::prompts_button::PromptLaunch;
use crate::toolbar::toolbar_collapse::{
    BACKLOG_TOOLBAR_COLLAPSE, TOOLBAR_COLLAPSE, TOOLBAR_ROW_CLASS, filters_collapsed,
    primary_collapsed, switcher_collapsed, terminal_tightened, use_toolbar_collapse_step,
};

/// Of two pages, so a change of the page empties what the search field holds by itself.
const BOARD_SEARCH: &str = "board-search";
const BACKLOG_SEARCH: &str = "backlog-search";

/// Each label once, in the order of JavaScript's `sort()`.
fn sorted_labels<'a>(labels: impl Iterator<Item = &'a String>) -> Vec<String> {
    let each: IndexSet<&String> = labels.collect();
    let mut sorted: Vec<String> = each.into_iter().cloned().collect();
    sorted.sort_by(|left, right| js::compare_units(left, right));
    sorted
}

fn levels(filters: &Shared<IndexSet<i64>>) -> IndexSet<usize> {
    let known = filters
        .iter()
        .filter_map(|level| usize::try_from(*level).ok());
    known.collect()
}

fn level_of(level: usize) -> i64 {
    i64::try_from(level).unwrap_or(i64::MAX)
}

#[component]
pub fn ViewToggle(
    onlaunchprompt: EventHandler<PromptLaunch>,
    ontogglecommandterminal: EventHandler<()>,
    command_terminal_open: bool,
) -> Element {
    let page = use_board_page();
    let active_view = use_shown(&BOARD, (), |state, ()| state.active_view);
    let (board_tasks, open_tasks) = use_shown(&BOARD, (), |state, ()| {
        (state.tasks.clone(), state.open_tasks())
    });
    let board_search = use_shown(&BOARD, (), |state, ()| state.board_search_query.clone());
    let focus_nonce = use_shown(&BOARD, (), |state, ()| state.board_search_focus_nonce);
    let (board_priorities, board_label_filters) = use_shown(&BOARD, (), |state, ()| {
        (state.priority_filters.clone(), state.label_filters.clone())
    });
    let backlog_items = use_store(page.backlog.store(), |state| state.items.clone());
    let backlog_search = use_store(page.backlog.store(), |state| state.search_query.clone());
    let (backlog_priorities, backlog_label_filters) = use_store(page.backlog.store(), |state| {
        (state.priority_filters.clone(), state.label_filters.clone())
    });
    let (priorities, label_colors) = use_store(page.configs.store(), |state| {
        let backlog = &state.config.backlog;
        (backlog.priorities.clone(), backlog.label_colors.clone())
    });
    let project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });

    let open_import = use_callback({
        let page = page.clone();
        move |source| {
            page.backlog
                .set(|state| state.import_source = Some(Shared::new(source)));
        }
    });

    use_effect_on(project_id.clone(), {
        let page = page.clone();
        move |project_id| {
            if project_id.is_some() {
                drop(page.workflows.load_workflows());
            }
        }
    });
    let foreign_homes = use_memo_with((board_tasks.clone(), project_id), |(tasks, project_id)| {
        let homes = tasks.iter().filter_map(|task| {
            task.workflow_id.as_ref().filter(|id| !id.is_empty())?;
            let home = task
                .workflow_project_id
                .as_ref()
                .filter(|id| !id.is_empty())?;
            (Some(home) != project_id.as_ref()).then_some(home)
        });
        sorted_labels(homes)
    });
    use_effect_on(foreign_homes, {
        let page = page.clone();
        move |homes| drop(page.workflows.load_home_summaries(homes.clone()))
    });

    let search_input = use_element_ref();
    let row = use_element_ref();
    let step = use_toolbar_collapse_step(&row);
    let is_backlog = active_view == BoardView::Backlog;
    let collapse = if is_backlog {
        BACKLOG_TOOLBAR_COLLAPSE
    } else {
        TOOLBAR_COLLAPSE
    };
    let switcher_hidden = switcher_collapsed(step);
    let filters_hidden = filters_collapsed(step);
    let primary_hidden = primary_collapsed(step);
    // A picked label stays in the list of a board where no card has it, or nobody could unpick it there.
    let board_labels = use_memo_with(
        (open_tasks, board_label_filters.clone()),
        |(tasks, picked)| {
            let of_tasks = tasks.iter().flat_map(|task| task.labels.iter());
            sorted_labels(picked.iter().chain(of_tasks))
        },
    );
    let backlog_labels = use_memo_with((backlog_items.clone(), board_tasks), |(items, tasks)| {
        let of_items = items.iter().flat_map(|item| item.labels.iter());
        sorted_labels(of_items.chain(tasks.iter().flat_map(|task| task.labels.iter())))
    });

    let last_focus = use_hook(|| Rc::new(Cell::new(0)));
    use_effect_on((focus_nonce, active_view), {
        let search_input = search_input.clone();
        move |(nonce, view)| {
            if *nonce == 0 || *nonce == last_focus.get() || *view == BoardView::Backlog {
                return;
            }
            last_focus.set(*nonce);
            if let Some(input) = search_input.get() {
                page::focus(&input);
                if let Some(input) = input.dyn_ref::<HtmlInputElement>() {
                    input.select();
                }
            }
        }
    });

    let count = backlog_items.len();
    let backlog_label = if count > 0 {
        t!(
            "{backlogItemCount, plural, one {Backlog, {backlogItemCountText} item} other {Backlog, {backlogItemCountText} items}}",
            backlogItemCount = count,
            backlogItemCountText = count.to_string()
        )
    } else {
        t!("Backlog")
    };
    let views = vec![
        SegmentedControlOption {
            test_id: Some("view-toggle-board".to_owned()),
            tip: switcher_hidden.then(|| t!("Board")),
            icon: Some(rsx! {
                span { class: collapse.view_switcher_icon,
                    Icon { icon: COLUMNS_3, size: 16.0 }
                }
            }),
            ..SegmentedControlOption::new(BoardView::Board, t!("Board"))
        },
        SegmentedControlOption {
            test_id: Some("view-toggle-backlog".to_owned()),
            tip: switcher_hidden.then(|| t!("Backlog")),
            aria_label: Some(backlog_label),
            icon: Some(rsx! {
                span { class: collapse.view_switcher_icon,
                    Icon { icon: LIST_TODO, size: 16.0 }
                }
            }),
            trailing: (count > 0).then(|| {
                rsx! {
                    CountBadge {
                        count,
                        variant: CountBadgeVariant::Tinted,
                        size: CountBadgeSize::Pill,
                        test_id: "view-toggle-backlog-count",
                    }
                }
            }),
            ..SegmentedControlOption::new(BoardView::Backlog, t!("Backlog"))
        },
    ];
    let command_terminal = rsx! {
        CommandTerminalSplitButton {
            collapse,
            label_hidden: filters_hidden,
            panel_open: command_terminal_open,
            ontoggle: ontogglecommandterminal,
            onlaunchprompt,
        }
    };
    let set_view = {
        let page = page.clone();
        move |view| page.board.set_active_view(view)
    };
    // A handler that changes the board's store.
    let on_board = |change: fn(&mut kangentic_ui_stores_board::board::BoardState)| {
        let page = page.clone();
        move || {
            page.board.set(change);
        }
    };
    let open_columns = on_board(|state| state.open_board_manager(None));
    let clear_board = on_board(kangentic_ui_stores_board::board::BoardState::clear_board_filters);
    let [search_board, search_backlog] = [page.clone(), page.clone()];
    let [toggle_board, toggle_backlog] = [page.clone(), page.clone()];
    let [label_board, label_backlog] = [page.clone(), page.clone()];
    let [clear_backlog, new_task] = [page.clone(), page.clone()];
    rsx! {
        div {
            onmounted: move |event| row.keep(&event),
            class: "flex items-center px-4 pt-2 pb-2 border-b border-edge min-w-0 {TOOLBAR_ROW_CLASS}",
            height: "{BOARD_TOOLBAR_HEIGHT_PX}px",
            "data-testid": "view-toggle",
            "data-collapse-step": "{step}",
            "data-collapse-filters": filters_hidden.then_some(""),
            "data-collapse-switcher": switcher_hidden.then_some(""),
            "data-collapse-primary": primary_hidden.then_some(""),
            "data-collapse-terminal": terminal_tightened(step).then_some(""),
            SegmentedControl {
                ground: SegmentedControlGround::Raised,
                aria_label: t!("View"),
                test_id: "view-toggle-group",
                class: "shrink-0",
                label_class: collapse.view_switcher_label,
                option_spacing_class: collapse.view_switcher_spacing,
                value: active_view,
                onchange: set_view,
                options: views,
            }
            div { class: collapse.divider }
            div { class: "flex items-center gap-1.5 shrink-0",
                {page.others.priorities_popover(collapse.filter_control, filters_hidden)}
                {page.others.labels_popover(collapse.filter_control, filters_hidden)}
                if !is_backlog {
                    Tooltip {
                        label: if primary_hidden { t!("Column Manager") } else { String::new() },
                        draw: move |tip: Vec<Attribute>| {
                            let open_columns = open_columns.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| open_columns(),
                                    "aria-label": t!("Column Manager"),
                                    class: "flex items-center gap-1.5 py-1.5 text-sm border rounded text-fg-muted hover:text-fg border-edge/50 hover:bg-surface-hover/40 transition-colors whitespace-nowrap {collapse.primary_action.button}",
                                    "data-testid": "column-manager-button",
                                    ..tip,
                                    Icon { icon: SETTINGS_2, size: 14.0, class: "shrink-0" }
                                    span { class: collapse.primary_action.label, {t!("Column Manager")} }
                                }
                            }
                        },
                    }
                }
            }
            div { class: collapse.divider }
            if is_backlog {
                ToolbarSearchFilter {
                    key: "{BACKLOG_SEARCH}",
                    search_value: backlog_search,
                    onsearchchange: move |text| {
                        search_backlog.backlog.set(|state| state.search_query = text);
                    },
                    search_placeholder: t!("Search backlog..."),
                    search_test_id: BACKLOG_SEARCH,
                    search_clear_test_id: "backlog-search-clear",
                    filter_test_id: "backlog-filter-btn",
                    priorities,
                    priority_filters: levels(&backlog_priorities),
                    ontogglepriority: move |level| {
                        toggle_backlog.backlog.set(|state| state.toggle_priority_filter(level_of(level)));
                    },
                    all_labels: backlog_labels,
                    label_colors,
                    label_filters: (*backlog_label_filters).clone(),
                    ontogglelabel: move |label: String| {
                        label_backlog.backlog.set(|state| state.toggle_label_filter(&label));
                    },
                    onclearfilters: move |()| {
                        clear_backlog.backlog.set(|state| state.clear_filters());
                    },
                    filter_collapse: collapse.filter_control,
                    filter_label_hidden: filters_hidden,
                }
                div { class: "ml-2 flex items-center gap-2 shrink-0",
                    Tooltip {
                        label: if primary_hidden { t!("New Task") } else { String::new() },
                        draw: move |tip: Vec<Attribute>| {
                            let page = new_task.clone();
                            rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        page.backlog.set(|state| state.show_new_dialog = true);
                                    },
                                    "aria-label": t!("New Task"),
                                    class: "flex items-center gap-1.5 py-1.5 text-sm font-medium bg-accent-emphasis hover:bg-accent text-accent-on rounded transition-colors whitespace-nowrap {collapse.primary_action.button}",
                                    "data-testid": "new-backlog-task-btn",
                                    ..tip,
                                    Icon { icon: PLUS, size: 14.0, class: "shrink-0" }
                                    span { class: collapse.primary_action.label, {t!("New Task")} }
                                }
                            }
                        },
                    }
                    {page.others.import_popover(open_import, collapse.filter_control, filters_hidden)}
                    {command_terminal}
                }
            } else {
                ToolbarSearchFilter {
                    key: "{BOARD_SEARCH}",
                    search_value: board_search,
                    onsearchchange: move |text| {
                        search_board.board.set(|state| state.board_search_query = text);
                    },
                    search_placeholder: t!("Search board..."),
                    search_input,
                    search_test_id: BOARD_SEARCH,
                    search_clear_test_id: "board-search-clear",
                    filter_test_id: "board-filter-btn",
                    priorities,
                    priority_filters: levels(&board_priorities),
                    ontogglepriority: move |level| {
                        toggle_board.board.set(|state| state.toggle_priority_filter(level_of(level)));
                    },
                    all_labels: board_labels,
                    label_colors,
                    label_filters: (*board_label_filters).clone(),
                    ontogglelabel: move |label: String| {
                        label_board.board.set(|state| state.toggle_label_filter(&label));
                    },
                    onclearfilters: move |()| clear_board(),
                    filter_collapse: collapse.filter_control,
                    filter_label_hidden: filters_hidden,
                }
                div { class: "ml-2 flex items-center gap-2 shrink-0", {command_terminal} }
            }
        }
    }
}
