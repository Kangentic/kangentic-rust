//! The bar at the top of the window, which moves it: `TitleBar.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::git::is_worktree_path;
use kangentic_shared_domain::project_boards::board_name_or_first;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::brand_mark::BrandMark;
use kangentic_ui_common::messages::send;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::{CHEVRON_RIGHT, MINUS, SQUARE, X};
use kangentic_ui_kit::{Icon, IconData, use_core};
use kangentic_ui_stores_board::board::BoardView;
use kangentic_window_api::messages::window::{Close, Maximize, Minimize};

use crate::app::use_layout_app;

#[component]
pub fn TitleBar(
    /// Whether it names the open project.
    #[props(default = true)]
    show_project_context: bool,
) -> Element {
    let app = use_layout_app();
    let core = use_core();
    let project = use_store(app.projects.store(), |projects| {
        let project = projects.current_project.as_ref();
        project.map(|project| (project.name.clone(), is_worktree_path(&project.path)))
    });
    // The backlog is of the whole project, so it names no board.
    let shown_board_id = use_store(app.board.store(), |board| {
        let is_shown = board.active_view == BoardView::Board;
        board.open_board().filter(|_| is_shown).map(str::to_owned)
    });
    let board_name = use_store(app.projects.store(), move |projects| {
        let boards = projects.boards_of(projects.current_id()?)?;
        let shown = boards.iter().filter(|_| boards.len() > 1);
        let shown = { shown }.find(|board| Some(&board.id) == shown_board_id.as_ref())?;
        Some(board_name_or_first(shown.name.as_deref()).to_owned())
    });
    let name_class = if board_name.is_none() {
        "text-base font-semibold text-fg truncate"
    } else {
        "text-base font-semibold truncate text-fg-muted"
    };
    let room = if app.is_mac { "pl-20 pr-3" } else { "px-3" };
    let preview_title = app
        .dev
        .as_ref()
        .and_then(|dev| dev.preview_task_title.clone());
    let preview_title = preview_title.filter(|title| !title.is_empty());
    let minimize = {
        let core = core.clone();
        use_callback(move |()| send(&core, Minimize {}))
    };
    let maximize = {
        let core = core.clone();
        use_callback(move |()| send(&core, Maximize {}))
    };
    let close = use_callback(move |()| send(&core, Close {}));
    rsx! {
        div {
            class: "@container/title-bar relative h-10 bg-surface border-b border-edge flex items-center select-none flex-shrink-0 {room}",
            style: "-webkit-app-region:drag",
            div { class: "flex items-center gap-1.5 flex-shrink-0",
                BrandMark { class: "w-5 h-5 text-fg-secondary" }
                span { class: "text-sm font-semibold text-fg-secondary",
                    "Kangentic"
                    if app.dev.is_some() {
                        span { "data-testid": "titlebar-dev-badge",
                            {" "}
                            {t!("(dev)")}
                        }
                    }
                }
                if let Some(title) = preview_title {
                    Tooltip {
                        label: title.clone(),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span {
                                class: "ml-1 px-2.5 py-0.5 rounded-full bg-surface-raised border border-edge text-fg-secondary text-sm font-semibold whitespace-nowrap",
                                ..tip,
                                {title.clone()}
                            }
                        },
                    }
                }
            }
            div { class: "flex-1 min-w-0 flex items-center justify-center gap-2 px-3",
                if let Some((name, is_worktree)) = project.filter(|_| show_project_context) {
                    div {
                        class: "min-w-0 flex items-center gap-2",
                        "data-testid": "titlebar-project-name",
                        Tooltip {
                            label: name.clone(),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                span { class: name_class, ..tip, {name.clone()} }
                            },
                        }
                        if let Some(board_name) = board_name {
                            span { class: "text-fg-faint flex-shrink-0",
                                Icon { icon: CHEVRON_RIGHT, size: 16.0 }
                            }
                            Tooltip {
                                label: board_name.clone(),
                                draw: move |tip: Vec<Attribute>| rsx! {
                                    span {
                                        class: "text-base font-semibold text-fg truncate",
                                        "data-testid": "titlebar-board-name",
                                        ..tip,
                                        {board_name.clone()}
                                    }
                                },
                            }
                        }
                        if is_worktree {
                            span { class: "text-xs text-amber-500/70 flex-shrink-0", {t!("(worktree)")} }
                        }
                    }
                }
            }
            div {
                class: "flex items-center gap-1",
                "data-testid": "titlebar-actions",
                style: "-webkit-app-region:no-drag",
                if !app.is_mac {
                    div { class: "contents", "data-testid": "window-controls",
                        WindowControl { icon: MINUS, size: 16.0, label: t!("Minimize"), onpress: minimize }
                        WindowControl { icon: SQUARE, size: 14.0, label: t!("Maximize"), onpress: maximize }
                        WindowControl {
                            icon: X,
                            size: 16.0,
                            label: t!("Close"),
                            onpress: close,
                            closes: true,
                        }
                    }
                }
            }
        }
    }
}

/// One of the window's own buttons.
#[component]
fn WindowControl(
    icon: IconData,
    size: f64,
    label: String,
    onpress: Callback<()>,
    #[props(default)] closes: bool,
) -> Element {
    let class = if closes {
        "p-1.5 hover:bg-red-600 rounded text-fg-muted hover:text-white transition-colors"
    } else {
        "p-1.5 hover:bg-surface-hover rounded text-fg-muted hover:text-fg transition-colors"
    };
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button { onclick: move |_| onpress(()), class, "aria-label": label.clone(), ..tip,
                    Icon { icon: icon.clone(), size }
                }
            },
        }
    }
}
