//! The frame around the board: the part of `AppLayout` whose screens are ported. The title bar, the rail, the
//! sidebar, the terminal panel and the status bar come with `ui-app` and `ui-sidebar`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_backlog::backlog_dialogs::BacklogDialogs;
use kangentic_ui_backlog::backlog_view::BacklogView;
use kangentic_ui_board::board_page::use_board_page;
use kangentic_ui_board::host_degraded_strip::HostDegradedStrip;
use kangentic_ui_board::kanban_board::KanbanBoard;
use kangentic_ui_board::view_toggle::ViewToggle;
use kangentic_ui_hooks::input::InputEvent;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_kit::use_core;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::screen::{BOARD, Screens, use_shown};
use wasm_bindgen::JsCast;

use super::pushes::TROUBLE;
use super::task_window::TaskWindow;
use super::toasts::ToastList;
use crate::messages::{AskBuild, NOT_YET};

/// `isEditableTarget`, for a key that was not pressed in a text field.
fn is_outside_a_field(event: &dyn InputEvent) -> bool {
    let target = event.page_event().and_then(web_sys::Event::target);
    let Some(element) = target.and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok()) else {
        return true;
    };
    let is_field = matches!(element.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT");
    !element.is_content_editable() && !is_field
}

#[component]
pub fn AppFrame() -> Element {
    let page = use_board_page();
    let core = use_core();
    let project = use_store(page.projects.store(), |state| state.current_project.clone());
    let is_board = use_shown(&BOARD, (), |state, ()| state.active_view == BoardView::Board);
    let can_add = is_board && project.is_some();
    use_keybinding(
        "task.create",
        {
            let board = page.board.clone();
            move |_| drop(board.set(|state| state.request_new_task()))
        },
        KeybindingOptions {
            enabled: can_add,
            ..KeybindingOptions::default()
        },
    );
    use_keybinding(
        "view.toggleBoardBacklog",
        {
            let board = page.board.clone();
            move |_| {
                board.set_active_view(if is_board {
                    BoardView::Backlog
                } else {
                    BoardView::Board
                });
            }
        },
        KeybindingOptions {
            enabled: project.is_some(),
            stop_propagation: false,
            ..KeybindingOptions::default()
        },
    );
    let toasts = page.toasts.clone();
    let not_yet = use_callback(move |()| {
        toasts.add_toast(NewToast::timed(
            ToastVariant::Info,
            "Not available yet".to_owned(),
            NOT_YET.to_owned(),
        ));
    });
    let screens = use_hook(Screens::here);
    use_keybinding(
        "search.plainFind",
        {
            let board = page.board.clone();
            move |_| {
                if is_board {
                    board.set(|state| state.request_board_search_focus());
                } else {
                    // The search over everything is not ported yet.
                    let _here = screens.enter();
                    not_yet.call(());
                }
            }
        },
        KeybindingOptions {
            when: Some(Rc::new(is_outside_a_field)),
            ..KeybindingOptions::default()
        },
    );
    // What is followed says nothing when there is no core. An answer does.
    let is_there = use_resource(move || {
        let core = core.clone();
        async move { core.request(&AskBuild {}).await }
    });
    let no_core = match &*is_there.read() {
        Some(Err(failure)) => Some(failure.message.clone()),
        _ => None,
    };
    let trouble = TROUBLE().or(no_core.filter(|_| project.is_none()));
    rsx! {
        div { class: "h-screen flex flex-col bg-surface",
            div { class: "flex flex-1 min-w-0 min-h-0", "data-dismiss-layer": "board",
                div { class: "flex-1 flex flex-col min-w-0",
                    if let Some(why) = trouble {
                        p { class: "p-4 text-sm text-danger", "data-testid": "trouble", {why} }
                    }
                    if let Some(project) = project {
                        ViewToggle {
                            onlaunchprompt: move |_| not_yet.call(()),
                            ontogglecommandterminal: move |()| not_yet.call(()),
                            command_terminal_open: false,
                        }
                        HostDegradedStrip { project }
                        div { class: "flex-1 min-h-0 overflow-hidden",
                            if is_board {
                                KanbanBoard {}
                            } else {
                                BacklogView {}
                            }
                        }
                        if !is_board {
                            BacklogDialogs {}
                        }
                    }
                }
            }
        }
        TaskWindow {}
        ToastList {}
    }
}
