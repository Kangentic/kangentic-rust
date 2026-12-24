use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::SessionStatus;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::dialogs::dialog_maximize::MaximizeToggleButton;
use kangentic_ui_common::header_action_button::{HeaderActionButton, SizedIcon};
use kangentic_ui_common::kebab_menu::{KebabMenu, KebabMenuItem};
use kangentic_ui_common::page::{self, ElementRef, WebEvent, use_document_bubble, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_cross_project_page::{AppPages, use_app_page_showing};
use kangentic_ui_hooks::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARROW_UP_TO_LINE, CHECK, COPY, MESSAGE_SQUARE, PICTURE_IN_PICTURE_2, SQUARE_TERMINAL, X,
};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use wasm_bindgen::JsCast;

use crate::app::use_windows_app;
use crate::context::{RevealTask, use_window_manager};
use crate::store::types::{ManagedWindow, WindowState};
use crate::views::{ConversationBodyLook, ConversationInput, ConversationView};

/// What a press on the title bar may hit without moving the window.
const INTERACTIVE: &str = "button, a, input, textarea, select, [role=\"button\"], [role=\"menuitem\"], [contenteditable=\"true\"], [data-no-drag]";

const BUTTON_CLASS: &str = "p-1.5 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover rounded transition-colors flex-shrink-0";

/// Whether an event hit something in the title bar that has a use for it.
///
/// Kept from the original: the menu is not in the title bar's element, so a press in the menu counts as one on the
/// bar itself.
fn is_interactive(event: Option<web_sys::Event>, title_bar: &ElementRef) -> bool {
    let target = event
        .and_then(|event| event.target())
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    let interactive = target.and_then(|target| target.closest(INTERACTIVE).ok()?);
    interactive.is_some_and(|interactive| title_bar.contains(Some(&interactive)))
}

/// A task's conversation in a window.
#[component]
pub fn ConversationWindow(
    window: Shared<ManagedWindow>,
    is_focused: bool,
    is_maximized: bool,
    title_bar_pointer_down: EventHandler<PointerEvent>,
    request_close: EventHandler<()>,
) -> Element {
    let app = use_windows_app();
    let context = use_window_manager();
    let (manager, layer) = (context.manager, context.layer);
    let id = window.id.clone();
    let mut is_hovering = use_signal(|| false);
    let open_project_id = use_store(&app.projects, |projects| projects.current_id().map(str::to_owned));
    let is_tiled = use_store(manager.store(), {
        let id = id.clone();
        move |state| {
            let window = state.window(&id);
            window.is_some_and(|window| window.state == WindowState::Tiled)
        }
    });
    use_effect_on((window.conversation_tab.clone(), id.clone()), {
        let manager = manager.clone();
        move |(tab, id)| {
            if tab.is_some() {
                manager.clear_conversation_tab(id);
            }
        }
    });

    let conversation = use_conversation(&window, open_project_id);
    let ConversationView {
        has_response,
        task_id,
        task_title,
        copied,
        copy_markdown,
        jump_to_start,
        body,
    } = conversation;
    let reveal = layer.reveal_task_detail.zip(task_id);
    let can_open_task = reveal.is_some();
    let open_task = {
        let project_id = window.project_id.clone();
        use_callback(move |()| {
            if let Some((reveal, task_id)) = reveal.clone() {
                let project_id = project_id.clone();
                reveal.call(RevealTask { task_id, project_id });
            }
        })
    };
    let toggle_maximized = {
        let (manager, id) = (manager.clone(), id.clone());
        use_callback(move |()| manager.toggle_maximize_window(&id))
    };
    let undock = {
        let (manager, id) = (manager.clone(), id.clone());
        move |_| manager.untile_window(&id)
    };

    let is_terminal_open = use_store(&app.sessions, |sessions| sessions.command_bar_visible);
    let is_page_showing = use_app_page_showing(&use_context::<AppPages>());
    let is_under_page = is_page_showing && manager.options().id_prefix == "board";
    let owns_keys = is_focused && !is_terminal_open && !is_under_page;
    let options = || KeybindingOptions {
        capture: true,
        enabled: owns_keys,
        ..KeybindingOptions::default()
    };
    let screens = use_hook(Screens::here);
    use_keybinding(
        "panel.maximize",
        {
            let screens = screens.clone();
            move |_| {
                let _screens = screens.enter();
                toggle_maximized.call(());
            }
        },
        options(),
    );
    use_keybinding(
        "panel.close",
        move |_| {
            let _screens = screens.enter();
            request_close.call(());
        },
        options(),
    );
    use_document_bubble(owns_keys, "keydown", move |event| {
        if page::is_key(&event, "Escape") {
            request_close.call(());
        }
    });

    let title_bar = use_element_ref();
    let press_title_bar = {
        let title_bar = title_bar.clone();
        move |event: PointerEvent| {
            let is_main = event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary);
            if is_main && !is_interactive(event.web(), &title_bar) {
                title_bar_pointer_down.call(event);
            }
        }
    };
    let double_click_title_bar = {
        let title_bar = title_bar.clone();
        move |event: MouseEvent| {
            if !is_interactive(event.web(), &title_bar) {
                toggle_maximized.call(());
            }
        }
    };
    let task_title = Some(task_title)
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| t!("Session"));
    let copy_icon = if copied {
        SizedIcon::drawn(|size| {
            rsx! {
                Icon { icon: CHECK, size, class: "text-green-400" }
            }
        })
    } else {
        COPY.into()
    };
    let close_label = t!("Close window");
    let undock_id = id.clone();
    rsx! {
        div {
            class: "flex h-full w-full flex-col overflow-hidden",
            "data-testid": "conversation-window",
            onmouseenter: move |_| is_hovering.set(true),
            onmouseleave: move |_| is_hovering.set(false),
            div {
                onmounted: move |event| title_bar.keep(&event),
                class: "border-b border-edge flex-shrink-0 select-none",
                "data-testid": "conversation-titlebar",
                onpointerdown: press_title_bar,
                ondoubleclick: double_click_title_bar,
                div { class: "flex items-center gap-2 px-4 py-3 min-w-0",
                    Icon { icon: MESSAGE_SQUARE, size: 15.0, class: "flex-shrink-0 text-fg-muted" }
                    div { class: "min-w-0 flex-1",
                        div {
                            class: "text-sm font-semibold text-fg truncate",
                            "data-testid": "conversation-title",
                            {task_title}
                        }
                    }
                    if can_open_task {
                        HeaderActionButton {
                            icon: SQUARE_TERMINAL,
                            onclick: move |_| open_task.call(()),
                            tip: t!("Open task"),
                            test_id: "conversation-open-task-button",
                        }
                    }
                    HeaderActionButton {
                        icon: copy_icon,
                        onclick: move |_| copy_markdown.call(()),
                        disabled: !has_response,
                        tip: t!("Copy conversation as Markdown"),
                        aria_label: t!("Copy conversation"),
                        test_id: "conversation-copy-markdown-button",
                    }
                    KebabMenu {
                        draw: move |close: Callback<()>| rsx! {
                            if can_open_task {
                                KebabMenuItem {
                                    icon: rsx! {
                                        Icon { icon: SQUARE_TERMINAL, size: 13.0 }
                                    },
                                    label: t!("Open task"),
                                    onclick: move |_| {
                                        open_task.call(());
                                        close.call(());
                                    },
                                    test_id: "conversation-open-task",
                                }
                            }
                            KebabMenuItem {
                                icon: rsx! {
                                    if copied {
                                        Icon { icon: CHECK, size: 13.0, class: "text-green-400" }
                                    } else {
                                        Icon { icon: COPY, size: 13.0 }
                                    }
                                },
                                label: t!("Copy conversation"),
                                onclick: move |_| {
                                    copy_markdown.call(());
                                    close.call(());
                                },
                                disabled: !has_response,
                                test_id: "conversation-copy-markdown",
                            }
                            if let Some(jump_to_start) = jump_to_start {
                                KebabMenuItem {
                                    icon: rsx! {
                                        Icon { icon: ARROW_UP_TO_LINE, size: 13.0 }
                                    },
                                    label: t!("Jump to start"),
                                    onclick: move |_| {
                                        jump_to_start.call(());
                                        close.call(());
                                    },
                                    test_id: "conversation-jump-to-start",
                                }
                            }
                        },
                    }
                    div { class: "w-px h-5 bg-surface-hover flex-shrink-0" }
                    if is_tiled {
                        Tooltip {
                            label: t!("Float this window out of the tiled layout"),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: undock.clone(),
                                    "aria-label": t!("Pop out"),
                                    "data-testid": "conversation-undock-{undock_id}",
                                    class: BUTTON_CLASS,
                                    ..tip,
                                    Icon { icon: PICTURE_IN_PICTURE_2, size: 16.0 }
                                }
                            },
                        }
                    }
                    MaximizeToggleButton {
                        is_maximized,
                        ontoggle: move |()| toggle_maximized.call(()),
                        test_id: "conversation-maximize-{id}",
                    }
                    Tooltip {
                        label: close_label.clone(),
                        keys: "panel.close",
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| request_close.call(()),
                                "aria-label": close_label.clone(),
                                "data-testid": "conversation-close",
                                class: BUTTON_CLASS,
                                ..tip,
                                Icon { icon: X, size: 16.0 }
                            }
                        },
                    }
                }
            }
            {
                body.with(ConversationBodyLook {
                    is_focused,
                    auto_follow_new_messages: !is_focused && !is_hovering(),
                })
            }
        }
    }
}

/// The conversation of a window. What it is asked to show once is in the window or, for one that was open already, in
/// the session store.
fn use_conversation(window: &Shared<ManagedWindow>, open_project_id: Option<String>) -> ConversationView {
    let app = use_windows_app();
    let manager = use_window_manager().manager;
    let shared_scroll_target = use_store(&app.sessions, {
        let anchor = window.anchor.clone();
        move |sessions| {
            let target = sessions.scroll_to_turn_uuid.clone();
            target.filter(|_| sessions.conversation_session_id.as_ref() == Some(&anchor))
        }
    });
    let tui_anchor = use_store(&app.sessions, |sessions| sessions.pending_tui_anchor.clone());
    let sessions = use_store(&app.sessions, |sessions| sessions.sessions.clone());
    let window_scroll_target = window.scroll_to_turn_uuid.clone();
    let scroll_consumed = {
        let (sessions, id) = (app.sessions.clone(), window.id.clone());
        let is_of_window = window_scroll_target.is_some();
        use_callback(move |()| {
            if is_of_window {
                manager.clear_window_scroll_target(&id);
            } else {
                sessions.set(|sessions| sessions.scroll_to_turn_uuid = None);
            }
        })
    };
    let tui_anchor_consumed = {
        let sessions = app.sessions.clone();
        use_callback(move |()| {
            sessions.set(|sessions| sessions.pending_tui_anchor = None);
        })
    };
    app.views.use_conversation(ConversationInput {
        project_id: window.project_id.clone().or(open_project_id),
        anchor_session_id: window.anchor.clone(),
        request_key: format!("conversation-window:{}", window.id),
        tab_request: window.conversation_tab.clone(),
        scroll_target: window_scroll_target.or(shared_scroll_target),
        on_scroll_consumed: scroll_consumed,
        tui_anchor,
        on_tui_anchor_consumed: tui_anchor_consumed,
        is_task_live: Rc::new(move |task_id| {
            sessions.iter().any(|session| {
                session.task_id == task_id
                    && matches!(session.status, SessionStatus::Running | SessionStatus::Queued)
            })
        }),
    })
}
