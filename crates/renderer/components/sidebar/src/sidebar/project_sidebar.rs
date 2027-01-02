//! The list of projects beside the board.

pub mod add_board_label;
pub mod board_context_menu;
pub mod command_terminal_summary_label;
pub mod group_context_menu;
pub mod group_header;
pub mod host_chip;
pub mod paused_task_list;
pub mod project_board_list;
pub mod project_context_menu;
pub mod project_list_item;
pub mod sidebar_activity_counts;
pub mod sidebar_background_menu;
pub mod sidebar_board_actions;
pub mod sidebar_command_terminal_indicator;
pub mod sidebar_counts;
pub mod sidebar_drag_ghost;
pub mod sidebar_drop;
pub mod sidebar_drop_slot;
pub mod sidebar_footer_actions;
pub mod sidebar_group_block;
pub mod sidebar_menu;
pub mod sidebar_name_dialog;
pub mod sidebar_paused_count;
pub mod sidebar_project_order;
pub mod sidebar_rename_input;
pub mod sidebar_row;
pub mod sidebar_row_counts;
pub mod sidebar_row_menu_button;
pub mod ungrouped_drop_spot;
pub mod use_sidebar_drag_drop;
pub mod use_sidebar_row_counts;

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_types::{
    Number, Project, ProjectBoardCreateInput, ProjectBoardSummary, ProjectFolderLeft, ProjectGroup,
    ProjectGroupCreateInput,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::layout::app_chrome::BOARD_TOOLBAR_HEIGHT_PX;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::projects::use_add_project::use_add_project;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{Direction, DragArea, DragId, DragOverlay, SortableList};
use kangentic_ui_kit::icon::{FOLDER, PANEL_LEFT_CLOSE, SEARCH, X};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Shared, start};
use kangentic_ui_stores_board::screen::{Screens, ask};
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;
use kangentic_ui_utils_text::projects::project_folder_toast::toast_project_folder_left;
use kangentic_window_api::messages::shell::{OpenPath, ShowItemInFolder};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use self::board_context_menu::BoardContextMenu;
use self::group_context_menu::GroupContextMenu;
use self::project_context_menu::ProjectContextMenu;
use self::project_list_item::ProjectListItem;
use self::sidebar_background_menu::SidebarBackgroundMenu;
use self::sidebar_board_actions as board_actions;
use self::sidebar_drag_ghost::{GroupDragGhost, ProjectDragGhost};
use self::sidebar_drop::{DropSide, UNGROUPED_CONTAINER, group_block_id, group_id_of_block};
use self::sidebar_drop_slot::SidebarDropSlot;
use self::sidebar_footer_actions::SidebarFooterActions;
use self::sidebar_group_block::SidebarGroupBlock;
use self::sidebar_menu::MenuPoint;
use self::sidebar_name_dialog::{SidebarNameDialog, SidebarNameSubject};
use self::sidebar_project_order::{MoveStep, move_project_by_step, sibling_projects};
use self::sidebar_row::SIDEBAR_ROW_LIST_CLASS;
use self::ungrouped_drop_spot::UngroupedDropSpot;
use self::use_sidebar_drag_drop::{SidebarDropPreview, SidebarGrouping, use_sidebar_drag_drop};
use crate::rich_text::with_strong;
use crate::toasts::WindowToasts;
use kangentic_ui_hooks::projects::sidebar_app::{SidebarApp, use_sidebar_app};

/// The projects whose name or folder has `term` in it, and the groups that have such a project. `term` is in
/// lower case.
fn find_projects(grouping: &SidebarGrouping, term: &str) -> SidebarGrouping {
    let find = |projects: &[Shared<Project>]| -> Vec<Shared<Project>> {
        let has_term = |text: &str| text.to_lowercase().contains(term);
        let is_match =
            |project: &&Shared<Project>| has_term(&project.name) || has_term(&project.path);
        projects.iter().filter(is_match).cloned().collect()
    };
    SidebarGrouping {
        sorted_groups: grouping.sorted_groups.clone(),
        ungrouped_projects: find(&grouping.ungrouped_projects),
        grouped_projects: grouping
            .grouped_projects
            .iter()
            .map(|(group_id, projects)| (group_id.clone(), find(projects)))
            .filter(|(_, projects)| !projects.is_empty())
            .collect(),
    }
}

/// Says how the deletion of a project went.
fn show_deleted(
    name: &str,
    outcome: Result<Option<ProjectFolderLeft>, CaughtError>,
    toasts: &Toasts,
    core: Core,
) {
    match outcome {
        Ok(Some(folder_left)) => {
            let screens = Screens::here();
            let show = move |path: &str| {
                let full_path = path.to_owned();
                let run = |rest| screens.spawn(rest);
                drop(ask(&core, run, ShowItemInFolder { full_path }));
            };
            toast_project_folder_left(&folder_left, &WindowToasts(toasts.clone()), Rc::new(show));
        }
        Ok(None) => {
            let title = t!("Project deleted");
            let message = t!("\"{name}\"", name = name);
            toasts.add_toast(NewToast::timed(ToastVariant::Info, title, message));
        }
        Err(error) => {
            let fields = ipc_failure_toast_fields(&error);
            let title = t!("Couldn't delete project");
            toasts.add_toast(NewToast {
                reported: fields.reported,
                ..NewToast::timed(ToastVariant::Error, title, fields.message)
            });
        }
    }
}

/// The place one step from `from` in a list of `len`, or `None` at its end.
fn step_from(from: usize, step: MoveStep, len: usize) -> Option<usize> {
    let to = match step {
        MoveStep::Up => from.checked_sub(1)?,
        MoveStep::Down => from + 1,
    };
    (to < len).then_some(to)
}

fn delete_question(board: &ProjectBoardSummary) -> String {
    let name = board_name_of(board);
    if board.task_count == Number::ZERO {
        return t!("Delete <0>{boardName}</0>?", boardName = name);
    }
    t!(
        "Delete <0>{boardName}</0> and its {taskCount, plural, one {# task} other {# tasks}}?",
        boardName = name,
        taskCount = board.task_count.get()
    )
}

/// A menu at the pointer, and the id of the row it is for.
type MenuTarget = (MenuPoint, String);

/// A board and the project it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BoardPlace {
    project_id: String,
    board_id: String,
}

/// The boards of the project that something open is about. They stay current while it is open.
fn use_boards_of(app: &SidebarApp, project_id: Option<String>) -> Vec<ProjectBoardSummary> {
    use_store(app.projects.store(), move |state| {
        let boards = project_id.as_deref().and_then(|id| state.boards_of(id));
        boards.unwrap_or_default().to_vec()
    })
}

#[component]
pub fn ProjectSidebar(ontogglesidebar: EventHandler<()>) -> Element {
    let app = use_sidebar_app();
    let core = use_core();
    let add_project = use_add_project();
    let projects = use_store(app.projects.store(), |state| state.projects.clone());
    let groups = use_store(app.projects.store(), |state| state.groups.clone());
    let current_id = use_store(app.projects.store(), |state| {
        state.current_id().map(ToOwned::to_owned)
    });
    let open_project_name = use_store(app.projects.store(), |state| {
        let open = state.current_project.as_ref();
        open.map(|project| project.name.clone())
    });

    let mut project_to_delete = use_signal(|| None::<Shared<Project>>);
    let mut group_to_delete = use_signal(|| None::<Shared<ProjectGroup>>);
    let mut board_to_delete = use_signal(|| None::<BoardPlace>);
    let mut name_subject = use_signal(|| None::<SidebarNameSubject>);
    let mut project_menu = use_signal(|| None::<MenuTarget>);
    let mut group_menu = use_signal(|| None::<MenuTarget>);
    let mut board_menu = use_signal(|| None::<(MenuPoint, BoardPlace)>);
    let mut background_menu = use_signal(|| None::<MenuPoint>);
    let mut renaming_project_id = use_signal(|| None::<String>);
    let mut renaming_group_id = use_signal(|| None::<String>);
    let mut renaming_board = use_signal(|| None::<BoardPlace>);
    let mut search = use_signal(String::new);
    let search_field = use_element_ref();

    let drag = {
        let (reorders, sets_group, reorders_groups) = (app.clone(), app.clone(), app.clone());
        use_sidebar_drag_drop(
            &projects,
            &groups,
            move |ids| drop(reorders.projects.reorder_projects(ids)),
            move |id, group_id| drop(sets_group.projects.set_project_group(id, group_id)),
            move |ids| drop(reorders_groups.projects.reorder_groups(ids)),
        )
    };

    let search_term = js::trim(&search.read()).to_lowercase();
    let is_searching = !search_term.is_empty();
    let shown = use_memo_with(
        (search_term, drag.grouping.clone()),
        |(search_term, grouping): &(String, Shared<SidebarGrouping>)| {
            if search_term.is_empty() {
                grouping.clone()
            } else {
                Shared::new(find_projects(grouping, search_term))
            }
        },
    );
    let shown_count = shown.ungrouped_projects.len()
        + shown.grouped_projects.values().map(Vec::len).sum::<usize>();

    // Answers false when the group could not be made, which leaves the dialog open with the typed name.
    let create_group = {
        let app = app.clone();
        use_callback(move |name: String| {
            let created = app.projects.create_group(&ProjectGroupCreateInput { name });
            let (toasts, screens) = (app.toasts.clone(), Screens::here());
            start(move |rest| screens.spawn(rest), async move {
                let Err(error) = created.await else {
                    return true;
                };
                let fields = ipc_failure_toast_fields(&error);
                let title = t!("Couldn't create group");
                toasts.add_toast(NewToast {
                    reported: fields.reported,
                    ..NewToast::timed(ToastVariant::Error, title, fields.message)
                });
                false
            })
        })
    };
    // The same for what the dialog asks for.
    let create_named = {
        let app = app.clone();
        use_callback(move |(subject, name): (SidebarNameSubject, String)| {
            let (project_id, source_board_id) = match subject {
                SidebarNameSubject::Group => return create_group.call(name),
                SidebarNameSubject::Board { project_id } => (project_id, None),
                SidebarNameSubject::Duplicate {
                    project_id,
                    source_board_id,
                } => (project_id, Some(source_board_id)),
            };
            let input = ProjectBoardCreateInput {
                name,
                source_board_id,
            };
            let (app, screens) = (app.clone(), Screens::here());
            let shows = screens.clone();
            start(move |rest| screens.spawn(rest), async move {
                let created = board_actions::create_board(app.clone(), project_id.clone(), input);
                let Some(board_id) = created.await else {
                    return false;
                };
                // The dialog closes meanwhile.
                shows.spawn(board_actions::show_new_board(app, project_id, board_id));
                true
            })
        })
    };
    let add_group = use_callback(move |()| name_subject.set(Some(SidebarNameSubject::Group)));
    let add_board = {
        let app = app.clone();
        use_callback(move |()| {
            if let Some(id) = app.projects.get().current_id() {
                let project_id = id.to_owned();
                name_subject.set(Some(SidebarNameSubject::Board { project_id }));
            }
        })
    };
    let start_add_project =
        use_callback(move |group_id: Option<String>| add_project.start_add_project(group_id));
    let add_to_no_group = use_callback(move |()| start_add_project.call(None));

    let confirm_delete = {
        let (app, core) = (app.clone(), core.clone());
        move |_: bool| {
            let Some(project) = project_to_delete.take() else {
                return;
            };
            let deleted = app.projects.delete_project(&project.id);
            let (app, core) = (app.clone(), core.clone());
            // The toast comes also when the sidebar is hidden meanwhile.
            Screens::here().spawn(async move {
                show_deleted(&project.name, deleted.await, &app.toasts, core);
            });
        }
    };
    let confirm_delete_group = {
        let app = app.clone();
        move |_: bool| {
            let Some(group) = group_to_delete.peek().clone() else {
                return;
            };
            let deleted = app.projects.delete_group(&group.id);
            spawn(async move {
                // One that failed leaves the dialog open and says nothing, as in the original.
                if deleted.await.is_ok() {
                    group_to_delete.set(None);
                }
            });
        }
    };
    let confirm_delete_board = {
        let app = app.clone();
        move |_: bool| {
            if let Some(BoardPlace {
                project_id,
                board_id,
            }) = board_to_delete.take()
            {
                // From the root, because its toast comes also when the sidebar is hidden meanwhile.
                Screens::here().spawn(board_actions::delete_board(
                    app.clone(),
                    project_id,
                    board_id,
                ));
            }
        }
    };
    // At the end of its list a group, a project or a board stays where it is.
    let move_group = {
        let (app, sorted_groups) = (app.clone(), drag.grouping.sorted_groups.clone());
        use_callback(move |(group_id, step): (String, MoveStep)| {
            let ids: Vec<String> = sorted_groups.iter().map(|group| group.id.clone()).collect();
            let Some(from) = ids.iter().position(|id| *id == group_id) else {
                return;
            };
            if let Some(to) = step_from(from, step, ids.len()) {
                drop(app.projects.reorder_groups(array_move(&ids, from, to)));
            }
        })
    };
    let reorder_boards = {
        let app = app.clone();
        use_callback(move |(project_id, board_ids): (String, Vec<String>)| {
            Screens::here().spawn(board_actions::reorder_boards(
                app.clone(),
                project_id,
                board_ids,
            ));
        })
    };
    let move_board = {
        let app = app.clone();
        use_callback(move |(place, step): (BoardPlace, MoveStep)| {
            let projects = app.projects.get();
            let boards = projects.boards_of(&place.project_id).unwrap_or_default();
            let ids: Vec<String> = boards.iter().map(|board| board.id.clone()).collect();
            let Some(from) = ids.iter().position(|id| *id == place.board_id) else {
                return;
            };
            if let Some(to) = step_from(from, step, ids.len()) {
                reorder_boards.call((place.project_id, array_move(&ids, from, to)));
            }
        })
    };
    let move_project = {
        let (app, grouping) = (app.clone(), drag.grouping.clone());
        use_callback(move |(project_id, step): (String, MoveStep)| {
            if let Some(order) = move_project_by_step(&grouping, &project_id, step) {
                drop(app.projects.reorder_projects(order));
            }
        })
    };

    let open_project = {
        let app = app.clone();
        use_callback(move |id: String| drop(app.projects.open_project(&id)))
    };
    let open_command_terminals = {
        let app = app.clone();
        use_callback(move |id: String| {
            let is_current = app.projects.get().current_id() == Some(id.as_str());
            let sessions = app.sessions.clone();
            let open = move || {
                sessions.set(|state| state.pending_open_command_terminal = true);
            };
            if is_current {
                open();
                return;
            }
            let opened = app.projects.open_project(&id);
            Screens::here().spawn(async move {
                if opened.await == OpenProjectOutcome::Opened {
                    open();
                }
            });
        })
    };
    let open_menu = use_callback(move |(event, project_id): (MouseEvent, String)| {
        project_menu.set(Some((MenuPoint::take(&event), project_id)));
    });
    let open_group_menu = use_callback(move |(event, group_id): (MouseEvent, String)| {
        group_menu.set(Some((MenuPoint::take(&event), group_id)));
    });
    let open_board = {
        let app = app.clone();
        use_callback(move |(project_id, board_id): (String, String)| {
            Screens::here().spawn(board_actions::open_board(app.clone(), project_id, board_id));
        })
    };
    let open_board_menu = use_callback(
        move |(event, project_id, board_id): (MouseEvent, String, String)| {
            let place = BoardPlace {
                project_id,
                board_id,
            };
            board_menu.set(Some((MenuPoint::take(&event), place)));
        },
    );
    let rename_board = {
        let app = app.clone();
        use_callback(
            move |(project_id, board_id, name): (String, String, String)| {
                renaming_board.set(None);
                let renamed = board_actions::rename_board(app.clone(), project_id, board_id, name);
                Screens::here().spawn(renamed);
            },
        )
    };
    let rename_project = {
        let app = app.clone();
        use_callback(move |(id, name): (String, String)| {
            drop(app.projects.rename_project(&id, &name));
            renaming_project_id.set(None);
        })
    };
    let rename_group = {
        let app = app.clone();
        use_callback(move |(id, name): (String, String)| {
            let renamed = app.projects.update_group(&id, &name);
            spawn(async move {
                // One that failed leaves the field open and says nothing, as in the original.
                if renamed.await.is_ok() {
                    renaming_group_id.set(None);
                }
            });
        })
    };
    let cancel_rename = use_callback(move |()| {
        renaming_project_id.set(None);
        renaming_board.set(None);
    });
    let cancel_group_rename = use_callback(move |()| renaming_group_id.set(None));
    let toggle_collapsed = {
        let app = app.clone();
        use_callback(move |id: String| drop(app.projects.toggle_group_collapsed(&id)))
    };

    // The empty row, where `is_here` says it is in this list.
    let slot_in = |container: &str, is_here: &dyn Fn(&SidebarDropPreview) -> bool| {
        let slot = drag.drop_preview.as_ref()?;
        let slot = Some(slot).filter(|slot| slot.container == container && is_here(slot))?;
        let held = projects
            .iter()
            .find(|project| project.id == slot.project_id)?;
        Some(rsx! {
            SidebarDropSlot {
                project_name: held.name.clone(),
                height_px: slot.height_px,
                is_grouped: container != UNGROUPED_CONTAINER,
            }
        })
    };
    let rows_of = |container: &str, container_projects: &[Shared<Project>]| -> Element {
        let is_grouped = container != UNGROUPED_CONTAINER;
        let renaming_board_of = |project: &Project| {
            let renaming = renaming_board.read();
            let renaming = renaming.as_ref();
            let renaming = renaming.filter(|place| place.project_id == project.id);
            renaming.map(|place| place.board_id.clone())
        };
        let slot_row = |project: &Project, side: DropSide| {
            slot_in(container, &|slot| {
                slot.anchor_id == project.id && slot.side == side
            })
        };
        let items: Vec<DragId> = container_projects
            .iter()
            .map(|project| DragId::from(project.id.as_str()))
            .collect();
        rsx! {
            SortableList { items, direction: Direction::Vertical,
                div { "data-sidebar-group-list": container.to_owned(), class: SIDEBAR_ROW_LIST_CLASS,
                    for project in container_projects.iter() {
                        Fragment { key: "{project.id}",
                            {slot_row(project, DropSide::Before)}
                            ProjectListItem {
                                project: project.clone(),
                                is_active: current_id.as_ref() == Some(&project.id),
                                is_renaming: renaming_project_id.read().as_ref() == Some(&project.id),
                                is_grouped,
                                renaming_board_id: renaming_board_of(project),
                                onselect: open_project,
                                onmenu: open_menu,
                                onrename: rename_project,
                                oncancelrename: cancel_rename,
                                onopencommandterminals: open_command_terminals,
                                onselectboard: open_board,
                                onboardmenu: open_board_menu,
                                onrenameboard: rename_board,
                                onreorderboards: reorder_boards,
                            }
                            {slot_row(project, DropSide::After)}
                        }
                    }
                }
            }
        }
    };
    // A search shows only the groups with a match, unfolded.
    let group_projects = |group: &ProjectGroup| {
        shown
            .grouped_projects
            .get(&group.id)
            .cloned()
            .unwrap_or_default()
    };
    let shown_groups: Vec<&Shared<ProjectGroup>> = shown
        .sorted_groups
        .iter()
        .filter(|group| !is_searching || shown.grouped_projects.contains_key(&group.id))
        .collect();
    let group_blocks: Vec<DragId> = shown_groups
        .iter()
        .map(|group| DragId::from(group_block_id(&group.id)))
        .collect();
    let group_rows = shown_groups.into_iter().enumerate().map(|(index, group)| {
        let projects = group_projects(group);
        let is_expanded = is_searching || !group.is_collapsed;
        let rows = (is_expanded && !projects.is_empty()).then(|| rows_of(&group.id, &projects));
        rsx! {
            SidebarGroupBlock {
                key: "{group.id}",
                group: group.clone(),
                projects,
                is_expanded,
                is_first_row: index == 0 && shown.ungrouped_projects.is_empty(),
                is_renaming: renaming_group_id.read().as_ref() == Some(&group.id),
                ontogglecollapsed: toggle_collapsed,
                onrename: rename_group,
                onmenu: open_group_menu,
                oncancelrename: cancel_group_rename,
                onopencommandterminals: open_command_terminals,
                {rows}
            }
        }
    });
    // Nobody hears of a failure, as in the original. The core has reported it.
    let open_folder = {
        let core = core.clone();
        use_callback(move |dir_path: String| {
            let screens = Screens::here();
            drop(ask(
                &core,
                |rest| screens.spawn(rest),
                OpenPath { dir_path },
            ));
        })
    };
    // The menus look their row up as they are drawn: its place and its group can change while one is open.
    let menu_boards = use_boards_of(&app, project_menu().map(|(_, id)| id));
    let project_menu_shown = project_menu().and_then(|(position, id)| {
        let project = projects.iter().find(|project| project.id == id)?.clone();
        let siblings = sibling_projects(&drag.grouping, &id);
        let is_first = siblings.first().is_some_and(|first| first.id == id);
        let is_last = siblings.last().is_some_and(|last| last.id == id);
        let (renamed, edited, moved, deleted) =
            (id.clone(), id.clone(), id.clone(), project.clone());
        let (settings, opened) = (project.clone(), project.clone());
        let (gets_board, copies_board) = (id.clone(), id.clone());
        let first_board_id = menu_boards.first().map(|board| board.id.clone());
        let (edits, configs, joins) = (app.clone(), app.configs.clone(), app.projects.clone());
        Some(rsx! {
            ProjectContextMenu {
                position,
                project,
                groups: drag.grouping.sorted_groups.clone(),
                has_several_boards: menu_boards.len() > 1,
                can_duplicate_board: first_board_id.is_some(),
                is_first,
                is_last,
                onrename: move |()| renaming_project_id.set(Some(renamed.clone())),
                oneditcolumns: move |()| {
                    let edits = board_actions::edit_board_columns(edits.clone(), edited.clone(), None);
                    Screens::here().spawn(edits);
                },
                onopensettings: move |()| {
                    configs.open_project_settings(&settings.path, &settings.name, None);
                },
                onopeninexplorer: move |()| open_folder.call(opened.path.clone()),
                onaddboard: move |()| {
                    let project_id = gets_board.clone();
                    name_subject.set(Some(SidebarNameSubject::Board { project_id }));
                },
                onduplicateboard: move |()| {
                    if let Some(source_board_id) = first_board_id.clone() {
                        let project_id = copies_board.clone();
                        name_subject
                            .set(Some(SidebarNameSubject::Duplicate { project_id, source_board_id }));
                    }
                },
                onmove: move |step| move_project.call((moved.clone(), step)),
                onmovetogroup: move |group_id: Option<String>| {
                    drop(joins.set_project_group(&id, group_id.as_deref()));
                },
                ondelete: move |()| project_to_delete.set(Some(deleted.clone())),
                onclose: move |()| project_menu.set(None),
            }
        })
    });
    let menu_boards = use_boards_of(&app, board_menu().map(|(_, place)| place.project_id));
    let board_menu_shown = board_menu().and_then(|(position, place)| {
        let board_id = &place.board_id;
        menu_boards.iter().find(|board| board.id == *board_id)?;
        let project = projects.iter().find(|project| project.id == place.project_id)?;
        let path = project.path.clone();
        let (renamed, edited, copied) = (place.clone(), place.clone(), place.clone());
        let (moved, deleted, edits) = (place.clone(), place.clone(), app.clone());
        Some(rsx! {
            BoardContextMenu {
                position,
                is_first: menu_boards.first().is_some_and(|first| first.id == *board_id),
                is_last: menu_boards.last().is_some_and(|last| last.id == *board_id),
                onrename: move |()| renaming_board.set(Some(renamed.clone())),
                oneditcolumns: move |()| {
                    let BoardPlace { project_id, board_id } = edited.clone();
                    let edits = board_actions::edit_board_columns(edits.clone(), project_id, Some(board_id));
                    Screens::here().spawn(edits);
                },
                onopeninexplorer: move |()| open_folder.call(path.clone()),
                onduplicate: move |()| {
                    let BoardPlace { project_id, board_id: source_board_id } = copied.clone();
                    name_subject.set(Some(SidebarNameSubject::Duplicate { project_id, source_board_id }));
                },
                onmove: move |step| move_board.call((moved.clone(), step)),
                ondelete: move |()| board_to_delete.set(Some(deleted.clone())),
                onclose: move |()| board_menu.set(None),
            }
        })
    });
    let group_menu_shown = group_menu().and_then(|(position, id)| {
        let groups = &drag.grouping.sorted_groups;
        let group = groups.iter().find(|group| group.id == id)?.clone();
        let (renamed, joined) = (id.clone(), id.clone());
        Some(rsx! {
            GroupContextMenu {
                position,
                is_first: groups.first().is_some_and(|first| first.id == id),
                is_last: groups.last().is_some_and(|last| last.id == id),
                onrename: move |()| renaming_group_id.set(Some(renamed.clone())),
                onaddproject: move |()| start_add_project.call(Some(joined.clone())),
                onmove: move |step| move_group.call((id.clone(), step)),
                ondelete: move |()| group_to_delete.set(Some(group.clone())),
                onclose: move |()| group_menu.set(None),
            }
        })
    });
    let naming = name_subject();
    let naming_project = naming.as_ref().and_then(SidebarNameSubject::project_id);
    let naming_boards = use_boards_of(&app, naming_project.map(str::to_owned));
    let deletes_from = board_to_delete().map(|place| place.project_id);
    // Read while the question shows, so that its number follows a task that comes or goes meanwhile.
    let delete_boards = use_boards_of(&app, deletes_from);
    let deleted_board = board_to_delete().and_then(|place| {
        let mut boards = delete_boards.into_iter();
        boards.find(|board| board.id == place.board_id)
    });
    let held = {
        let (projects, current_id, shown) = (projects.clone(), current_id.clone(), shown.clone());
        let ungrouped = drag.grouping.ungrouped_projects.clone();
        use_callback(move |id: DragId| {
            if let Some(group_id) = group_id_of_block(&id) {
                let Some(group) = shown
                    .sorted_groups
                    .iter()
                    .find(|group| group.id == group_id)
                else {
                    return VNode::empty();
                };
                let projects = shown.grouped_projects.get(group_id).cloned();
                return rsx! {
                    GroupDragGhost {
                        group: group.clone(),
                        projects: projects.unwrap_or_default(),
                        is_expanded: is_searching || !group.is_collapsed,
                    }
                };
            }
            let Some(project) = projects.iter().find(|project| *project.id == *id) else {
                return VNode::empty();
            };
            rsx! {
                ProjectDragGhost {
                    project: project.clone(),
                    is_active: current_id.as_ref() == Some(&project.id),
                    is_grouped: ungrouped.iter().all(|candidate| candidate.id != project.id),
                }
            }
        })
    };

    rsx! {
        div { class: "w-full h-full bg-surface-raised flex flex-col flex-shrink-0",
            div {
                class: "flex flex-shrink-0 items-center gap-2 px-3 border-b border-edge box-border",
                height: "{BOARD_TOOLBAR_HEIGHT_PX}px",
                "data-testid": "project-sidebar-header",
                span { class: "text-xs font-semibold uppercase tracking-wider text-fg-faint", {t!("Projects")} }
                if !projects.is_empty() {
                    CountBadge {
                        count: projects.len(),
                        variant: CountBadgeVariant::Tinted,
                        size: CountBadgeSize::Pill,
                        class: "text-fg-faint",
                        test_id: "sidebar-projects-count",
                    }
                }
                div { class: "flex-1 min-w-0" }
                Tooltip {
                    label: t!("Hide projects"),
                    keys: "view.toggleSidebar",
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| ontogglesidebar.call(()),
                            class: "-mr-1 flex-shrink-0 p-1 hover:bg-surface-hover rounded text-fg-muted hover:text-fg transition-colors",
                            "aria-label": t!("Hide projects"),
                            "data-testid": "sidebar-collapse-button",
                            ..tip,
                            Icon { icon: PANEL_LEFT_CLOSE, size: 16.0 }
                        }
                    },
                }
            }
            div { class: "flex-shrink-0 px-3 py-2.5 border-b border-edge",
                div { class: "relative",
                    Icon {
                        icon: SEARCH,
                        size: 14.0,
                        class: "absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-disabled pointer-events-none",
                    }
                    input {
                        onmounted: {
                            let field = search_field.clone();
                            move |event| field.keep(&event)
                        },
                        r#type: "text",
                        value: "{search}",
                        oninput: move |event| search.set(event.value()),
                        onkeydown: move |event| {
                            if event.key() == Key::Escape {
                                search.set(String::new());
                                if let Some(field) = search_field.get()
                                    && let Some(field) = field.dyn_ref::<HtmlElement>()
                                {
                                    let _ = field.blur();
                                }
                            }
                        },
                        placeholder: t!("Search projects..."),
                        "data-testid": "project-sidebar-search",
                        class: "w-full h-8 bg-surface/50 border border-edge/50 rounded-md text-xs text-fg placeholder-fg-muted pl-7 pr-7 outline-none focus:border-edge-input transition-colors",
                    }
                    if !search.read().is_empty() {
                        Tooltip {
                            label: t!("Clear search"),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| search.set(String::new()),
                                    class: "absolute right-2 top-1/2 -translate-y-1/2 text-fg-disabled hover:text-fg-muted transition-colors",
                                    "data-testid": "project-sidebar-search-clear",
                                    "aria-label": t!("Clear search"),
                                    ..tip,
                                    Icon { icon: X, size: 14.0 }
                                }
                            },
                        }
                    }
                }
            }
            div {
                class: "@container flex-1 overflow-y-auto",
                "data-testid": "sidebar-project-list",
                oncontextmenu: move |event| {
                    event.prevent_default();
                    background_menu.set(Some(MenuPoint::of(&event)));
                },
                DragArea {
                    collision: drag.collision,
                    press_distance: DRAG_START_DISTANCE_PX,
                    by_keyboard: false,
                    on_start: drag.on_start,
                    on_move: drag.on_move,
                    on_over: drag.on_move,
                    on_end: drag.on_end,
                    on_cancel: move |_| drag.on_cancel.call(()),
                    if shown.ungrouped_projects.is_empty() {
                        UngroupedDropSpot { {slot_in(UNGROUPED_CONTAINER, &|_| true)} }
                    } else {
                        {rows_of(UNGROUPED_CONTAINER, &shown.ungrouped_projects)}
                    }
                    SortableList { items: group_blocks, direction: Direction::Vertical, {group_rows} }
                    DragOverlay { content: held }
                }
                if projects.is_empty() {
                    div { class: "p-6 text-center",
                        Icon { icon: FOLDER, size: 32.0, class: "mx-auto text-fg-disabled mb-2" }
                        div { class: "text-sm text-fg-faint", {t!("No projects yet")} }
                        div { class: "text-xs text-fg-disabled mt-1", {t!("Use Add project below to open a folder")} }
                    }
                }
                if !projects.is_empty() && is_searching && shown_count == 0 {
                    div { class: "p-6 text-center",
                        Icon { icon: SEARCH, size: 24.0, class: "mx-auto text-fg-disabled mb-2" }
                        div { class: "text-sm text-fg-faint", {t!("No projects match")} }
                        div { class: "text-xs text-fg-disabled mt-1 truncate",
                            {t!("\"{search}\"", search = search())}
                        }
                    }
                }
            }
            SidebarFooterActions {
                onaddproject: add_to_no_group,
                onaddgroup: add_group,
                onaddboard: add_board,
                open_project_name: open_project_name.clone(),
            }
            if let Some(position) = background_menu() {
                SidebarBackgroundMenu {
                    position,
                    open_project_name,
                    onaddgroup: add_group,
                    onaddproject: add_to_no_group,
                    onaddboard: add_board,
                    onclose: move |()| background_menu.set(None),
                }
            }
            {project_menu_shown}
            {board_menu_shown}
            {group_menu_shown}
            if let Some(subject) = naming {
                SidebarNameDialog {
                    subject: subject.clone(),
                    boards: naming_boards,
                    oncreate: move |name| create_named.call((subject.clone(), name)),
                    onclose: move |()| name_subject.set(None),
                }
            }
            if let Some(board) = deleted_board {
                ConfirmDialog {
                    title: t!("Delete board"),
                    message: rsx! {
                        p { {with_strong(&delete_question(&board))} }
                    },
                    confirm_label: t!("Delete"),
                    variant: ConfirmVariant::Danger,
                    onconfirm: confirm_delete_board,
                    oncancel: move |()| board_to_delete.set(None),
                }
            }
            if let Some(project) = project_to_delete() {
                ConfirmDialog {
                    title: t!("Delete Project"),
                    message: rsx! {
                        p {
                            {
                                with_strong(
                                    &t!(
                                        "Are you sure you want to delete <0>\"{projectName}\"</0>?",
                                        projectName = &project.name
                                    ),
                                )
                            }
                            " "
                            {t!("This will remove the project from Kangentic but won't delete any files on disk.")}
                        }
                    },
                    confirm_label: t!("Delete"),
                    variant: ConfirmVariant::Danger,
                    onconfirm: confirm_delete,
                    oncancel: move |()| project_to_delete.set(None),
                }
            }
            if let Some(group) = group_to_delete() {
                ConfirmDialog {
                    title: t!("Delete Group"),
                    message: rsx! {
                        p {
                            {with_strong(&t!("Delete group <0>\"{groupName}\"</0>?", groupName = &group.name))}
                            " "
                            {
                                t!(
                                    "{groupProjectCount, plural, one {Its # project will become ungrouped.} other {Its # projects will become ungrouped.}}",
                                    groupProjectCount = projects
                                        .iter()
                                        .filter(|project| project.group_id.as_ref() == Some(&group.id))
                                        .count()
                                )
                            }
                        }
                    },
                    confirm_label: t!("Delete"),
                    variant: ConfirmVariant::Danger,
                    onconfirm: confirm_delete_group,
                    oncancel: move |()| group_to_delete.set(None),
                }
            }
        }
    }
}
