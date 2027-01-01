//! The menu of a project's saved prompts, under a button or beside a menu's row.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::board::prompts::BoardPrompt;
use kangentic_ui_common::marks::swimlane_icons::RegistryIcon;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, PopoverVertical, use_popover_position,
};
use kangentic_ui_common::page::{self, ElementRef, use_element_ref};
use kangentic_ui_kit::icon::{CHEVRON_LEFT, CHEVRON_RIGHT, FEATHER, MESSAGE_SQUARE_TEXT, SETTINGS};
use kangentic_ui_kit::{INERT, Icon};
use kangentic_ui_stores_board::screen::{use_effect_after_children, use_effect_on};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::board_page::{BoardPage, use_board_page};

const ITEM_CLASS: &str = "flex w-full items-center gap-2 px-3 py-1.5 text-left text-xs text-fg-tertiary hover:bg-surface-hover hover:text-fg focus:bg-surface-hover focus:text-fg focus:outline-none";

fn open_prompt_settings(page: &BoardPage, project_path: &str) {
    let state = page.projects.get();
    let known = state
        .projects
        .iter()
        .find(|project| project.path == project_path);
    let folder = || {
        project_path
            .split(['\\', '/'])
            .rfind(|part| !part.is_empty())
    };
    let name = known
        .map(|project| project.name.as_str())
        .or_else(folder)
        .unwrap_or(project_path);
    page.configs
        .open_project_settings(project_path, name, Some("boardPrompts"));
}

#[component]
fn PromptRows(
    prompts: Vec<BoardPrompt>,
    list_class: Option<&'static str>,
    onpick: EventHandler<String>,
    onmanage: EventHandler<()>,
    test_id_prefix: String,
) -> Element {
    rsx! {
        div { class: list_class, role: "presentation",
            if prompts.is_empty() {
                div {
                    class: "px-3 py-1.5 text-xs text-fg-faint",
                    "data-testid": "{test_id_prefix}-empty",
                    {t!("No prompts yet")}
                }
            }
            for prompt in prompts {
                button {
                    key: "{prompt.id}",
                    r#type: "button",
                    role: "menuitem",
                    tabindex: "-1",
                    class: ITEM_CLASS,
                    "data-testid": "{test_id_prefix}-{prompt.id}",
                    onclick: {
                        let id = prompt.id.clone();
                        move |_| onpick.call(id.clone())
                    },
                    RegistryIcon {
                        name: prompt.icon.clone(),
                        fallback: MESSAGE_SQUARE_TEXT,
                        size: 14.0,
                        class: "shrink-0",
                    }
                    span { class: "truncate", {prompt.name.clone()} }
                }
            }
        }
        div {
            class: "my-1 shrink-0 border-t border-edge-input/50",
            role: "separator",
        }
        button {
            r#type: "button",
            role: "menuitem",
            tabindex: "-1",
            class: ITEM_CLASS,
            "data-testid": "{test_id_prefix}-manage",
            onclick: move |_| onmanage.call(()),
            Icon { icon: SETTINGS, size: 14.0, class: "shrink-0" }
            span { class: "truncate", {t!("Manage prompts")} }
        }
    }
}

/// The row the arrow keys, Home and End go to.
fn next_row(key: &str, current: Option<usize>, count: usize) -> Option<usize> {
    match key {
        "Home" => Some(0),
        "End" => Some(count - 1),
        "ArrowDown" => Some(current.map_or(0, |current| (current + 1) % count)),
        // With none focused the original counts from one before the first.
        "ArrowUp" => Some(current.map_or_else(
            || (2 * count).saturating_sub(2) % count,
            |current| (current + count - 1) % count,
        )),
        _ => None,
    }
}

/// `onclose` is told whether the button gets the keyboard back.
#[component]
pub fn PromptsPopover(
    open: bool,
    onclose: EventHandler<bool>,
    trigger: ElementRef,
    menu_id: String,
    project_path: Option<String>,
    #[props(default)] show_heading: bool,
    onpick: EventHandler<String>,
    #[props(into)] test_id: String,
    #[props(into)] option_test_id_prefix: String,
    /// The edge of the button the menu grows from.
    #[props(default = PopoverHorizontal::Right)]
    align: PopoverHorizontal,
) -> Element {
    let page = use_board_page();
    let prompts = page
        .others
        .use_project_board_prompts(project_path.as_deref(), open);
    let popover = use_element_ref();
    let placement = use_popover_position(&trigger, &popover, open, PopoverOptions::FIXED);
    use_effect_on(open, {
        let popover = popover.clone();
        move |open| {
            let first = popover
                .get()
                .filter(|_| *open)
                .and_then(|popover| popover.query_selector("[role=\"menuitem\"]").ok().flatten());
            if let Some(first) = first {
                page::focus(&first);
            }
        }
    });
    page::use_outside_press(open, [&trigger, &popover], move || onclose.call(false));
    page::use_document_capture(open, "keydown", {
        let popover = popover.clone();
        move |event| {
            if page::is_key(&event, "Escape") {
                event.prevent_default();
                event.stop_immediate_propagation();
                onclose.call(true);
                return;
            }
            let focused = page::focused();
            let holds = popover.contains(focused.as_ref().map(AsRef::as_ref));
            let Some(menu) = popover.get().filter(|_| holds) else {
                return;
            };
            if page::is_key(&event, "Tab") {
                onclose.call(true);
                return;
            }
            let Some(key) = event
                .dyn_ref::<web_sys::KeyboardEvent>()
                .map(web_sys::KeyboardEvent::key)
            else {
                return;
            };
            let rows = page::all_in(&menu, "[role=\"menuitem\"]");
            if rows.is_empty() {
                return;
            }
            let current = rows.iter().position(|row| focused.as_ref() == Some(row));
            if let Some(next) = next_row(&key, current, rows.len()) {
                event.prevent_default();
                page::focus(&rows[next]);
            }
        }
    });
    let origin = match (placement.vertical, align) {
        (PopoverVertical::Above, PopoverHorizontal::Left) => "bottom left",
        (PopoverVertical::Above, PopoverHorizontal::Right) => "bottom right",
        (PopoverVertical::Below, PopoverHorizontal::Left) => "top left",
        (PopoverVertical::Below, PopoverHorizontal::Right) => "top right",
    };
    let onmanage = move |()| {
        onclose.call(false);
        if let Some(project_path) = project_path.as_ref().filter(|path| !path.is_empty()) {
            open_prompt_settings(&page, project_path);
        }
    };
    let heading_test_id = format!("{test_id}-heading");
    rsx! {
        OverlayPopover {
            open,
            "inert": (!open).then_some(INERT),
            popover,
            portal: true,
            role: "menu",
            id: menu_id,
            transform_origin: origin,
            class: "fixed z-[2147483646] w-64 max-h-[min(24rem,var(--popover-available-height,24rem))] overflow-y-auto rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl",
            "data-testid": test_id,
            if show_heading {
                div {
                    role: "presentation",
                    class: "flex items-center gap-1.5 px-3 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-faint select-none",
                    "data-testid": heading_test_id,
                    Icon { icon: FEATHER, size: 11.0, class: "shrink-0" }
                    {t!("Prompts")}
                }
            }
            PromptRows {
                prompts: prompts.to_vec(),
                onpick,
                onmanage,
                test_id_prefix: option_test_id_prefix,
            }
        }
    }
}

const FLYOUT_LIST_CLASS: &str = "max-h-[140px] min-h-0 overflow-y-auto";

/// Keeps the flyout as tall as its menu at most, and inside it.
fn fit_in_menu(trigger: &ElementRef, flyout: &ElementRef) -> Option<()> {
    let trigger = trigger.get()?.dyn_into::<HtmlElement>().ok()?;
    let flyout = flyout.get()?.dyn_into::<HtmlElement>().ok()?;
    let menu_height = trigger.offset_parent()?.client_height();
    let style = flyout.style();
    style
        .set_property("max-height", &format!("{menu_height}px"))
        .ok()?;
    let past_bottom = trigger.offset_top() + flyout.offset_height() - menu_height;
    let up = past_bottom.max(0).min(trigger.offset_top());
    style.set_property("top", &format!("{}px", -up)).ok()
}

/// The prompts beside a row of another menu.
#[component]
pub fn PromptsFlyout(
    project_path: Option<String>,
    onpick: EventHandler<String>,
    onclose: EventHandler<()>,
    #[props(into)] test_id_prefix: String,
) -> Element {
    let page = use_board_page();
    let prompts = page
        .others
        .use_project_board_prompts(project_path.as_deref(), true);
    let mut open = use_signal(|| false);
    let trigger = use_element_ref();
    let flyout = use_element_ref();
    let options = PopoverOptions {
        mode: PopoverMode::Flyout,
        ..PopoverOptions::default()
    };
    let placement = use_popover_position(&trigger, &flyout, open(), options);
    // After the effect that places the flyout, which writes its `top` and its height too.
    use_effect_after_children((open(), prompts.len()), {
        let (trigger, flyout) = (trigger.clone(), flyout.clone());
        move |(open, _)| open.then(|| fit_in_menu(&trigger, &flyout))
    });
    let Some(project_path) = project_path.filter(|path| !path.is_empty()) else {
        return VNode::empty();
    };
    let is_left = placement.horizontal == PopoverHorizontal::Left;
    let is_open = open();
    let look = if is_open {
        "bg-surface-hover text-fg"
    } else {
        ""
    };
    rsx! {
        div {
            onmounted: move |event| trigger.keep(&event),
            class: "relative",
            onmouseenter: move |_| open.set(true),
            onmouseleave: move |_| open.set(false),
            button {
                r#type: "button",
                onclick: move |_| open.toggle(),
                "aria-haspopup": "menu",
                "aria-expanded": "{is_open}",
                class: "w-full text-left px-3 py-1.5 [@media(max-height:720px)]:py-1 text-xs text-fg-tertiary hover:bg-surface-hover hover:text-fg transition-colors flex items-center gap-2 {look}",
                "data-testid": "{test_id_prefix}-prompts",
                Icon { icon: FEATHER, size: 14.0 }
                span { class: "flex-1", {t!("Prompts")} }
                Icon { icon: if is_left { CHEVRON_LEFT } else { CHEVRON_RIGHT }, size: 14.0 }
            }
            if is_open {
                div {
                    onmounted: move |event| flyout.keep(&event),
                    role: "menu",
                    transform_origin: if is_left { "right center" } else { "left center" },
                    class: "absolute flex w-56 flex-col bg-surface-raised border border-edge-input rounded-md shadow-xl z-50 py-1 overlay-popover-in",
                    "data-testid": "{test_id_prefix}-prompts-menu",
                    PromptRows {
                        prompts: prompts.to_vec(),
                        list_class: FLYOUT_LIST_CLASS,
                        onpick,
                        onmanage: move |()| {
                            onclose.call(());
                            open_prompt_settings(&page, &project_path);
                        },
                        test_id_prefix: "{test_id_prefix}-prompt",
                    }
                }
            }
        }
    }
}
