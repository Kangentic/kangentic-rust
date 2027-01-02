use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Project, ProjectBoardSummary};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{DragItemOptions, MoveStyle, use_drag_item};
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_RIGHT};
use kangentic_ui_stores::Shared;

use super::host_chip::HostChip;
use super::project_board_list::ProjectBoardList;
use super::sidebar_rename_input::SidebarRenameInput;
use super::sidebar_row::{
    SIDEBAR_ROW_CLASS, activate_row_on_key, project_name_class, project_row_indent,
};
use super::sidebar_row_menu_button::SidebarRowMenuButton;
use super::use_sidebar_drag_drop::RowElements;
use super::use_sidebar_row_counts::{ProjectCounts, use_project_boards_shown};

/// The board this project shows, or `None` when the project is not open.
fn use_open_board_id(
    project_id: &str,
    is_active: bool,
    boards: &[ProjectBoardSummary],
) -> Option<String> {
    let app = use_sidebar_app();
    let shown = use_store(app.board.store(), move |board| {
        let open_board = board.open_board().filter(|_| is_active);
        open_board.map(str::to_owned)
    });
    if !is_active {
        return None;
    }
    let known = |id: &String| boards.iter().any(|board| board.id == *id);
    shown
        .filter(known)
        // The project was opened a moment ago, and the board's store still has the columns of the one before.
        .or_else(|| {
            let configs = app.configs.get();
            let saved = configs.global_config.open_board_by_project.as_ref()?;
            saved.get(project_id).filter(|id| known(id)).cloned()
        })
        .or_else(|| boards.first().map(|board| board.id.clone()))
}

/// A project's row, and its boards under it when it has several. The block around them is what a drag moves, so the boards go
/// with their project, and the project's own row is what starts the drag.
///
/// A project with several boards holds them the way a group holds projects: a click on its row folds them, and a click on a
/// board opens it.
#[component]
pub fn ProjectListItem(
    project: Shared<Project>,
    is_active: bool,
    is_renaming: bool,
    is_grouped: bool,
    /// The board whose name is being edited, when it is one of this project's.
    renaming_board_id: Option<String>,
    /// Gets the project's id, as `onopencommandterminals` does.
    onselect: EventHandler<String>,
    /// Gets the project's id. Where to open the menu is where the event was.
    onmenu: EventHandler<(MouseEvent, String)>,
    /// Gets the project's id and its new name.
    onrename: EventHandler<(String, String)>,
    oncancelrename: EventHandler<()>,
    onopencommandterminals: EventHandler<String>,
    /// Gets the project's id and the board's, as the rest of these does.
    onselectboard: EventHandler<(String, String)>,
    onboardmenu: EventHandler<(MouseEvent, String, String)>,
    onrenameboard: EventHandler<(String, String, String)>,
    /// Gets the project's id and all its boards in their new order.
    onreorderboards: EventHandler<(String, Vec<String>)>,
) -> Element {
    let app = use_sidebar_app();
    let shown = use_project_boards_shown(&project.id);
    let (has_several_boards, is_folded) = (shown.has_several_boards, shown.is_folded);
    let open_board_id = use_open_board_id(&project.id, is_active, &shown.boards);
    // While its boards show, the row of the open one is the selected row.
    let is_selected = is_active && !shown.shows_boards;
    let row = use_element_ref();
    let rows = use_hook(try_consume_context::<RowElements>);
    use_drop({
        let (id, row) = (project.id.clone(), row.clone());
        move || {
            if let Some(rows) = rows {
                rows.remove(&id, &row);
            }
        }
    });
    let mut options = DragItemOptions::sortable(project.id.as_str());
    options.move_style = MoveStyle::RestsStill;
    let item = use_drag_item(options);
    // No key picks a project up, and the row has a use of its own for Enter and Space.
    let mut handle = item.handle();
    handle.retain(|attribute| !matches!(attribute.name, "onkeydown" | "onmounted"));
    let indent = match (has_several_boards, is_grouped) {
        (true, true) => "pl-[9px]",
        (true, false) => "pl-px",
        (false, _) => project_row_indent(is_grouped),
    };
    let look = if is_selected {
        "bg-surface-hover text-fg"
    } else {
        "text-fg-muted hover:bg-surface-hover/50 hover:text-fg-tertiary"
    };
    let host = project.remote.clone().flatten();
    let project_id = project.id.clone();
    let renamed = project_id.clone();
    let (pressed, opened) = (project_id.clone(), project_id.clone());
    let activate = {
        let id = project_id.clone();
        use_callback(move |()| {
            if has_several_boards {
                app.configs.set_project_folded(&id, !is_folded);
            } else {
                onselect.call(id.clone());
            }
        })
    };
    let boards = shown.shows_boards.then(|| {
        let [selected, menu, renamed, reordered] = [(); 4].map(|()| project_id.clone());
        rsx! {
            ProjectBoardList {
                project_id: project_id.clone(),
                boards: shown.boards,
                open_board_id,
                is_grouped,
                renaming_board_id,
                onselect: move |board_id| onselectboard.call((selected.clone(), board_id)),
                onmenu: move |(event, board_id)| onboardmenu.call((event, menu.clone(), board_id)),
                onrename: move |(board_id, name)| onrenameboard.call((renamed.clone(), board_id, name)),
                oncancelrename,
                onreorder: move |board_ids| onreorderboards.call((reordered.clone(), board_ids)),
            }
        }
    });
    rsx! {
        div {
            "data-testid": "project-block-{project_id}",
            opacity: if item.is_dragging() { "0.4" } else { "1" },
            ..item.node(),
            div {
                onmounted: {
                    let id = project_id.clone();
                    move |event| {
                        row.keep(&event);
                        if let Some(rows) = rows {
                            rows.add(&id, &row);
                        }
                    }
                },
                "aria-expanded": has_several_boards.then(|| (!is_folded).to_string()),
                onclick: move |_| activate.call(()),
                onkeydown: move |event| activate_row_on_key(&event, || activate.call(())),
                oncontextmenu: move |event| onmenu.call((event, pressed.clone())),
                "data-testid": "project-row-{project_id}",
                "data-active": if is_active { "true" } else { "false" },
                class: "group {SIDEBAR_ROW_CLASS} transition-colors cursor-pointer outline-none {indent} {look}",
                ..handle,
                div { class: "flex items-center gap-2 min-w-0",
                    if has_several_boards {
                        span {
                            class: "-mr-1 flex-shrink-0 p-0.5 text-fg-muted",
                            "data-testid": "project-fold-{project_id}",
                            Icon { icon: if is_folded { CHEVRON_RIGHT } else { CHEVRON_DOWN }, size: 14.0 }
                        }
                    }
                    if is_renaming {
                        SidebarRenameInput {
                            name: project.name.clone(),
                            text_class: "text-sm font-medium",
                            onrename: move |name| onrename.call((renamed.clone(), name)),
                            oncancel: oncancelrename,
                        }
                    } else {
                        span { class: "flex flex-1 min-w-0 items-center gap-1.5",
                            span {
                                class: "truncate min-w-0 select-none {project_name_class(is_selected)}",
                                "data-testid": "project-name-{project_id}",
                                {project.name.clone()}
                            }
                            if let Some(host) = host {
                                HostChip { host_id: host.host_id }
                            }
                        }
                    }
                    ProjectCounts { project: project.clone(), shows_boards: shown.shows_boards, onopencommandterminals }
                    SidebarRowMenuButton {
                        is_selected,
                        label: t!("Open menu for {projectName}", projectName = &project.name),
                        test_id: "project-menu-{project_id}",
                        onopen: move |event| onmenu.call((event, opened.clone())),
                    }
                }
            }
            {boards}
        }
    }
}
