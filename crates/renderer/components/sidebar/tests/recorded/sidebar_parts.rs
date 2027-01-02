//! The menus, the dialog and the group row of the left panel, each by itself, and the numbers a row shows.

use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_types::ProjectBoardSummary;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::{CollisionInput, DragArea, provide_drag_help};
use kangentic_ui_sidebar::sidebar::project_sidebar::board_context_menu::BoardContextMenu;
use kangentic_ui_sidebar::sidebar::project_sidebar::group_context_menu::GroupContextMenu;
use kangentic_ui_sidebar::sidebar::project_sidebar::group_header::GroupHeader;
use kangentic_ui_sidebar::sidebar::project_sidebar::project_context_menu::ProjectContextMenu;
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_background_menu::SidebarBackgroundMenu;
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_counts::{
    AgentCounts, count_running_agents, paused_count_fits, roll_up_command_terminals,
};
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_drag_ghost::{
    BoardDragGhost, GroupDragGhost, ProjectDragGhost,
};
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_menu::MenuPoint;
use kangentic_ui_sidebar::sidebar::project_sidebar::sidebar_name_dialog::{
    SidebarNameDialog, SidebarNameSubject,
};
use kangentic_ui_stores::{Shared, start};
use kangentic_ui_stores_board::SessionState;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::drawn::drawn;
use crate::load;
use crate::markup::{Around, without_drag_texts};
use crate::shared::FakeApp;
use crate::shared::draws::{Help, fill, given};

/// A project or a group with what the recording leaves out of it.
fn row<Row: DeserializeOwned>(given: &Value) -> Shared<Row> {
    let mut row = json!({
        "github_url": null, "default_agent": "claude", "default_model": null, "default_effort": null,
        "last_opened": "2026-11-02T09:00:00.000Z", "created_at": "2026-11-02T09:00:00.000Z",
    });
    for (name, value) in given.as_object().unwrap() {
        row[name] = value.clone();
    }
    Shared::new(serde_json::from_value(row).unwrap())
}

fn rows<Row: DeserializeOwned>(props: &Value, name: &str) -> Vec<Shared<Row>> {
    given::<Vec<Value>>(props, name).iter().map(row).collect()
}

/// What the dialog makes. A recording without one makes a group.
fn subject(props: &Value) -> SidebarNameSubject {
    let id = |name: &str| given::<String>(&props["subject"], name);
    match props["subject"]["kind"].as_str() {
        Some("board") => SidebarNameSubject::Board {
            project_id: id("projectId"),
        },
        Some("duplicate") => SidebarNameSubject::Duplicate {
            project_id: id("projectId"),
            source_board_id: id("sourceBoardId"),
        },
        _ => SidebarNameSubject::Group,
    }
}

#[component]
fn Part() -> Element {
    let (app, name, props) = use_context::<(FakeApp, String, Value)>();
    kangentic_ui_common::outside::use_outside_provider(|| Rc::new(Around { app: app.clone() }));
    app.provide();
    let help = use_hook(|| Rc::new(Help::follow()));
    provide_drag_help(help);
    let position = MenuPoint { x: 40.0, y: 60.0 };
    let is = |name: &str| given::<bool>(&props, name);
    rsx! {
        DragArea {
            press_distance: 5.0,
            collision: |input: CollisionInput| closest_center(&input),
            match name.as_str() {
                "projectMenu" => rsx! {
                    ProjectContextMenu {
                        position,
                        project: row(&props["project"]),
                        groups: rows(&props, "groups"),
                        has_several_boards: is("hasSeveralBoards"),
                        can_duplicate_board: given::<Option<bool>>(&props, "canDuplicateBoard").unwrap_or(true),
                        is_first: is("isFirst"),
                        is_last: is("isLast"),
                        onrename: |()| {},
                        oneditcolumns: |()| {},
                        onopensettings: |()| {},
                        onopeninexplorer: |()| {},
                        onaddboard: |()| {},
                        onduplicateboard: |()| {},
                        onmove: |_| {},
                        onmovetogroup: |_| {},
                        ondelete: |()| {},
                        onclose: |()| {},
                    }
                },
                "groupMenu" => rsx! {
                    GroupContextMenu {
                        position,
                        is_first: is("isFirst"),
                        is_last: is("isLast"),
                        onrename: |()| {},
                        onaddproject: |()| {},
                        onmove: |_| {},
                        ondelete: |()| {},
                        onclose: |()| {},
                    }
                },
                "boardMenu" => rsx! {
                    BoardContextMenu {
                        position,
                        is_first: is("isFirst"),
                        is_last: is("isLast"),
                        onrename: |()| {},
                        oneditcolumns: |()| {},
                        onopeninexplorer: |()| {},
                        onduplicate: |()| {},
                        onmove: |_| {},
                        ondelete: |()| {},
                        onclose: |()| {},
                    }
                },
                "backgroundMenu" => rsx! {
                    SidebarBackgroundMenu {
                        position,
                        open_project_name: given::<Option<String>>(&props, "openProjectName"),
                        onaddboard: |()| {},
                        onaddgroup: |()| {},
                        onaddproject: |()| {},
                        onclose: |()| {},
                    }
                },
                "nameDialog" => rsx! {
                    SidebarNameDialog {
                        subject: subject(&props),
                        boards: given::<Vec<ProjectBoardSummary>>(&props, "boards"),
                        oncreate: |_: String| start(drop, async { true }),
                        onclose: |()| {},
                    }
                },
                "groupHeader" => rsx! {
                    GroupHeader {
                        group: row(&props["group"]),
                        projects: rows(&props, "projects"),
                        is_expanded: is("isExpanded"),
                        is_first_row: is("isFirstRow"),
                        is_renaming: is("isRenaming"),
                        ontogglecollapsed: |_| {},
                        onrename: |_| {},
                        onmenu: |_| {},
                        oncancelrename: |()| {},
                        onopencommandterminals: |_| {},
                        handle: Vec::new(),
                    }
                },
                "projectGhost" => rsx! {
                    ProjectDragGhost {
                        project: row(&props["project"]),
                        is_active: is("isActive"),
                        is_grouped: is("isGrouped"),
                    }
                },
                "boardGhost" => {
                    let board: ProjectBoardSummary = serde_json::from_value(props["board"].clone()).unwrap();
                    rsx! {
                        BoardDragGhost {
                            project_id: given::<String>(&props, "projectId"),
                            name: board_name_of(&board),
                            board_id: board.id,
                            is_active: is("isActive"),
                            is_grouped: is("isGrouped"),
                        }
                    }
                }
                "groupGhost" => rsx! {
                    GroupDragGhost {
                        group: row(&props["group"]),
                        projects: rows(&props, "projects"),
                        is_expanded: is("isExpanded"),
                    }
                },
                other => rsx! { "There is no {other}" },
            }
        }
    }
}

#[test]
fn a_menu_a_dialog_and_a_group_row_are_drawn_as_in_the_original() {
    for case in load("newer/sidebar-parts") {
        let app = FakeApp::new(Box::new(drop));
        if let Some(state) = case.raw_argument(2) {
            fill(&app, state);
        }
        let mut page = VirtualDom::new(Part);
        let part: (FakeApp, String, Value) = (app, case.argument(0), case.argument(1));
        page.insert_any_root_context(Box::new(part));
        page.rebuild_in_place();
        page.mark_all_dirty();
        page.render_immediate(&mut NoOpMutations);
        case.assert_returns(&without_drag_texts(drawn(&dioxus_ssr::render(&page))));
    }
}

fn sessions(state: &Value) -> SessionState {
    let all: Vec<Value> = given(state, "sessions");
    SessionState {
        sessions: Shared::new(
            all.into_iter()
                .map(|session| Shared::new(serde_json::from_value(session).unwrap()))
                .collect(),
        ),
        session_activity: Shared::new(given(state, "sessionActivity")),
        ..SessionState::default()
    }
}

#[test]
fn a_row_counts_the_agents_and_the_terminals_of_its_projects() {
    for case in load("newer/sidebar-counts") {
        let (state, ids) = (sessions(&case.argument(0)), case.argument::<Vec<String>>(1));
        let agents = count_running_agents(&state, |session| ids.contains(&session.project_id));
        let terminals = roll_up_command_terminals(&state, &ids);
        case.assert_returns(&json!({
            "agents": { "idleCount": agents.idle, "thinkingCount": agents.thinking },
            "terminals": {
                "terminalCount": terminals.count,
                "terminalTone": format!("{:?}", terminals.tone).to_lowercase(),
                "terminalProjectId": terminals.project_id,
            },
        }));
    }
}

#[test]
fn the_paused_count_goes_when_three_others_show() {
    for case in load("newer/sidebar-paused-fits") {
        let agents = AgentCounts {
            idle: case.argument(0),
            thinking: case.argument(1),
        };
        case.assert_returns(&paused_count_fits(agents, case.argument(2)));
    }
}

/// The browser's own limits are not in the recording, because a first drawing measures nothing.
#[test]
fn a_menu_stays_in_the_window() {
    let corner = |x: f64, y: f64, size: (f64, f64)| {
        let at = MenuPoint { x, y }.within((964.0, 600.0), size);
        (at.x, at.y)
    };
    assert_eq!(corner(100.0, 200.0, (160.0, 300.0)), (100.0, 200.0));
    assert_eq!(corner(900.0, 500.0, (160.0, 300.0)), (796.0, 292.0));
    assert_eq!(corner(2.0, 3.0, (160.0, 300.0)), (8.0, 8.0));
    // Higher than the window: its top is what stays in view.
    assert_eq!(corner(100.0, 200.0, (160.0, 700.0)), (100.0, 8.0));
}
