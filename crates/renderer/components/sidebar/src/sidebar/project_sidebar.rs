//! The list of projects beside the board.

pub mod command_terminal_summary_label;
pub mod group_context_menu;
pub mod group_header;
pub mod host_chip;
mod menu;
pub mod project_context_menu;
pub mod project_list_item;
mod rename_field;
pub mod sidebar_activity_counts;
pub mod sidebar_background_menu;
pub mod sidebar_command_terminal_indicator;
pub mod sidebar_drop;
pub mod sidebar_drop_slot;
pub mod sidebar_footer_actions;
pub mod sidebar_paused_count;
pub mod sidebar_project_order;
pub mod use_sidebar_drag_drop;

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Project, ProjectFolderLeft, ProjectGroup, ProjectGroupCreateInput};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::layout::app_chrome::BOARD_TOOLBAR_HEIGHT_PX;
use kangentic_ui_common::page::{focus, stop_context_menu, use_element_ref};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_hooks::projects::use_add_project::use_add_project;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{Direction, DragArea, DragId, DragOverlay, SortableList};
use kangentic_ui_kit::icon::{FOLDER, FOLDER_TREE, PANEL_LEFT_CLOSE, SEARCH, X};
use kangentic_ui_kit::link::{Core, use_core};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::{Screens, ask, use_effect_on};
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;
use kangentic_ui_utils_text::projects::project_folder_toast::toast_project_folder_left;
use kangentic_window_api::messages::shell::{OpenPath, ShowItemInFolder};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

pub use menu::MenuPosition;

use self::group_context_menu::GroupContextMenu;
use self::group_header::GroupHeader;
use self::project_context_menu::ProjectContextMenu;
use self::project_list_item::ProjectListItem;
use self::sidebar_background_menu::SidebarBackgroundMenu;
use self::sidebar_drop::{DropSide, UNGROUPED_CONTAINER};
use self::sidebar_drop_slot::SidebarDropSlot;
use self::sidebar_footer_actions::SidebarFooterActions;
use self::use_sidebar_drag_drop::{SidebarGrouping, use_sidebar_drag_drop};
use crate::rich_text::with_strong;
use crate::toasts::WindowToasts;
use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;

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

    let mut project_to_delete = use_signal(|| None::<Shared<Project>>);
    let mut group_to_delete = use_signal(|| None::<Shared<ProjectGroup>>);
    let mut creating_group = use_signal(|| false);
    let mut new_group_name = use_signal(String::new);
    let new_group_field = use_element_ref();
    let mut context_menu = use_signal(|| None::<(MenuPosition, Shared<Project>)>);
    let mut group_context_menu = use_signal(|| None::<(MenuPosition, Shared<ProjectGroup>)>);
    let mut background_menu = use_signal(|| None::<MenuPosition>);
    let mut renaming_project_id = use_signal(|| None::<String>);
    let mut renaming_group_id = use_signal(|| None::<String>);
    let mut search = use_signal(String::new);
    let search_field = use_element_ref();

    let drag = {
        let (reorders, sets_group) = (app.clone(), app.clone());
        use_sidebar_drag_drop(
            &projects,
            &groups,
            move |ids| drop(reorders.projects.reorder_projects(ids)),
            move |id, group_id| drop(sets_group.projects.set_project_group(id, group_id)),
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

    use_effect_on(creating_group(), {
        let field = new_group_field.clone();
        move |is_creating: &bool| {
            if let Some(field) = field.get().filter(|_| *is_creating) {
                focus(&field);
            }
        }
    });
    let close_new_group = use_callback(move |()| {
        creating_group.set(false);
        new_group_name.set(String::new());
    });
    let new_group = use_callback(move |()| {
        creating_group.toggle();
        new_group_name.set(String::new());
    });
    let submit_new_group = {
        let app = app.clone();
        use_callback(move |()| {
            let name = js::trim(&new_group_name.peek()).to_owned();
            if name.is_empty() {
                close_new_group.call(());
                return;
            }
            let created = app.projects.create_group(&ProjectGroupCreateInput { name });
            spawn(async move {
                // One that failed leaves the field open and says nothing, as in the original.
                if created.await.is_ok() {
                    close_new_group.call(());
                }
            });
        })
    };
    let start_add_project = use_callback(move |()| add_project.start_add_project());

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
    // Moves a group by one place. At the end of the list it stays where it is.
    let move_group = {
        let (app, sorted_groups) = (app.clone(), drag.grouping.sorted_groups.clone());
        use_callback(move |(group_id, is_up): (String, bool)| {
            let ids: Vec<String> = sorted_groups.iter().map(|group| group.id.clone()).collect();
            let Some(from) = ids.iter().position(|id| *id == group_id) else {
                return;
            };
            let to = if is_up {
                from.checked_sub(1)
            } else {
                Some(from + 1)
            };
            if let Some(to) = to.filter(|to| *to < ids.len()) {
                drop(app.projects.reorder_groups(array_move(&ids, from, to)));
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
    let open_menu = use_callback(move |(event, project): (MouseEvent, Shared<Project>)| {
        context_menu.set(Some((MenuPosition::take(&event), project)));
    });
    let open_group_menu =
        use_callback(move |(event, group): (MouseEvent, Shared<ProjectGroup>)| {
            group_context_menu.set(Some((MenuPosition::take(&event), group)));
        });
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
    let cancel_rename = use_callback(move |()| renaming_project_id.set(None));
    let cancel_group_rename = use_callback(move |()| renaming_group_id.set(None));
    let toggle_collapsed = {
        let app = app.clone();
        use_callback(move |id: String| drop(app.projects.toggle_group_collapsed(&id)))
    };

    let rows_of = |container: &str,
                   container_projects: &[Shared<Project>],
                   is_grouped: bool|
     -> Element {
        let slot = drag
            .drop_preview
            .as_ref()
            .filter(|slot| slot.container == container);
        let slot_name = slot
            .and_then(|slot| {
                projects
                    .iter()
                    .find(|project| project.id == slot.project_id)
            })
            .map(|project| project.name.clone());
        let slot_row = |project: &Project, side: DropSide| {
            let slot = slot.filter(|slot| slot.anchor_id == project.id && slot.side == side)?;
            let project_name = slot_name.clone()?;
            Some(rsx! {
                SidebarDropSlot { project_name, height_px: slot.height_px, is_grouped }
            })
        };
        let items: Vec<DragId> = container_projects
            .iter()
            .map(|project| DragId::from(project.id.as_str()))
            .collect();
        rsx! {
            SortableList { items, direction: Direction::Vertical,
                div { "data-sidebar-group-list": container.to_owned(),
                    for project in container_projects.iter() {
                        Fragment { key: "{project.id}",
                            {slot_row(project, DropSide::Before)}
                            ProjectListItem {
                                project: project.clone(),
                                is_active: current_id.as_ref() == Some(&project.id),
                                is_renaming: renaming_project_id.read().as_ref() == Some(&project.id),
                                is_grouped,
                                onselect: open_project,
                                onmenu: open_menu,
                                onrename: rename_project,
                                oncancelrename: cancel_rename,
                                onopencommandterminals: open_command_terminals,
                            }
                            {slot_row(project, DropSide::After)}
                        }
                    }
                }
            }
        }
    };
    let group_rows = shown
        .sorted_groups
        .iter()
        .enumerate()
        .filter_map(|(index, group)| {
            let group_projects = shown
                .grouped_projects
                .get(&group.id)
                .map_or(&[][..], Vec::as_slice);
            let is_empty = group_projects.is_empty();
            if is_searching && is_empty {
                return None;
            }
            let shows_rows = (is_searching || !group.is_collapsed) && !is_empty;
            let is_last = index + 1 == shown.sorted_groups.len();
            Some(rsx! {
                Fragment { key: "{group.id}",
                    GroupHeader {
                        group: group.clone(),
                        project_count: group_projects.len(),
                        is_renaming: renaming_group_id.read().as_ref() == Some(&group.id),
                        ontogglecollapsed: toggle_collapsed,
                        onrename: rename_group,
                        onmenu: open_group_menu,
                        oncancelrename: cancel_group_rename,
                    }
                    if shows_rows {
                        {rows_of(&group.id, group_projects, true)}
                    }
                    if is_last && !shown.ungrouped_projects.is_empty() && shows_rows {
                        div { class: "my-1.5 mx-3 border-b border-fg-disabled/50" }
                    }
                }
            })
        });
    let held_project = {
        let (projects, current_id) = (projects.clone(), current_id.clone());
        use_callback(move |id: DragId| {
            let Some(project) = projects.iter().find(|project| *project.id == *id) else {
                return VNode::empty();
            };
            let look = if current_id.as_ref() == Some(&project.id) {
                "border-accent text-fg"
            } else {
                "border-edge text-fg-muted"
            };
            rsx! {
                div { class: "bg-surface-raised border rounded px-3 py-1.5 text-sm shadow-lg opacity-90 {look}",
                    div { class: "flex items-center gap-2 min-w-0",
                        span { class: "flex-shrink-0 w-1.5 h-1.5 rounded-full bg-fg-faint" }
                        span { class: "truncate font-medium", {project.name.clone()} }
                    }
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
            div { class: "flex-shrink-0 px-3 py-2.5",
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
                    background_menu.set(Some(MenuPosition::of(&event)));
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
                    {group_rows}
                    if !shown.ungrouped_projects.is_empty() {
                        {rows_of(UNGROUPED_CONTAINER, &shown.ungrouped_projects, false)}
                    }
                    if creating_group() {
                        div { class: "mx-2 my-1.5 flex items-center gap-2 px-3 py-2.5 rounded-md border border-accent/50 bg-surface-hover/30",
                            Icon { icon: FOLDER_TREE, size: 16.0, class: "text-accent-fg flex-shrink-0" }
                            input {
                                onmounted: move |event| new_group_field.keep(&event),
                                value: "{new_group_name}",
                                oninput: move |event| new_group_name.set(event.value()),
                                oncontextmenu: move |event| stop_context_menu(&event),
                                onfocusout: move |_| close_new_group.call(()),
                                onkeydown: move |event| match event.key() {
                                    Key::Enter => submit_new_group.call(()),
                                    Key::Escape => close_new_group.call(()),
                                    _ => {}
                                },
                                placeholder: t!("Group name"),
                                class: "flex-1 min-w-0 text-sm bg-transparent text-fg outline-none placeholder:text-fg-disabled",
                            }
                        }
                    }
                    DragOverlay { content: held_project }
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
            SidebarFooterActions { onaddproject: start_add_project, onnewgroup: new_group }
            if let Some(position) = background_menu() {
                SidebarBackgroundMenu {
                    position,
                    onaddproject: start_add_project,
                    onnewgroup: new_group,
                    onclose: move |()| background_menu.set(None),
                }
            }
            if let Some((position, project)) = context_menu() {
                ProjectContextMenu {
                    position,
                    project,
                    groups: drag.grouping.sorted_groups.clone(),
                    onrename: move |project: Shared<Project>| renaming_project_id.set(Some(project.id.clone())),
                    // Nobody hears of a failure, as in the original. The core has reported it.
                    onopeninexplorer: move |project: Shared<Project>| {
                        let screens = Screens::here();
                        let dir_path = project.path.clone();
                        drop(ask(&core, |rest| screens.spawn(rest), OpenPath { dir_path }));
                    },
                    onopensettings: {
                        let app = app.clone();
                        move |project: Shared<Project>| {
                            app.configs.open_project_settings(&project.path, &project.name, None);
                        }
                    },
                    ondelete: move |project| project_to_delete.set(Some(project)),
                    onmovetogroup: {
                        let app = app.clone();
                        move |(id, group_id): (String, String)| {
                            drop(app.projects.set_project_group(&id, Some(&group_id)));
                        }
                    },
                    onremovefromgroup: {
                        let app = app.clone();
                        move |id: String| drop(app.projects.set_project_group(&id, None))
                    },
                    onclose: move |()| context_menu.set(None),
                }
            }
            if let Some((position, group)) = group_context_menu() {
                GroupContextMenu {
                    position,
                    is_first: drag.grouping.sorted_groups.first().is_some_and(|first| first.id == group.id),
                    // As in the original, also when the group is gone and was the only one.
                    is_last: drag.grouping.sorted_groups.last().is_none_or(|last| last.id == group.id),
                    group,
                    onrename: move |group: Shared<ProjectGroup>| renaming_group_id.set(Some(group.id.clone())),
                    onmoveup: move |group: Shared<ProjectGroup>| move_group.call((group.id.clone(), true)),
                    onmovedown: move |group: Shared<ProjectGroup>| move_group.call((group.id.clone(), false)),
                    ondelete: move |group| group_to_delete.set(Some(group)),
                    onclose: move |()| group_context_menu.set(None),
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
