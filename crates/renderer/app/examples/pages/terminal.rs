//! A pane with a terminal, as `TerminalTab` of the original has one, without what other crates draw over it. It
//! stands beside the walked part of the page, because the elements of the two terminals differ. A walk reads what the
//! terminal shows.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{AppConfigTerminal, Number};
use kangentic_ui_app::hooks::use_terminal::theme::resolve_terminal_background;
use kangentic_ui_app::hooks::use_terminal::{ReloadOptions, TerminalOptions, use_terminal};
use kangentic_ui_app::hooks::use_terminal_refit::{
    RefitOptions, RefitTerminal, use_terminal_refit,
};
use kangentic_ui_app::use_terminal_page;
use kangentic_ui_common::overlays::portal::Portal;
use kangentic_ui_common::page::{self, Frame, Timeout};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::terminal::use_deferred_terminal_init::{
    TerminalInitCallbacks, use_deferred_terminal_init,
};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::terminal::terminal_find::FindDirection;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::stage::{ACTS, Same, Told, given, read};

#[component]
pub fn ShownTerminal(walked: Value, app: Same) -> Element {
    let told = use_context::<Told>().0;
    let session_id: Option<String> = read(&walked, "sessionId");
    let settings = use_store(app.0.window.stores.configs.store(), |state| {
        state.config.terminal.clone()
    });
    let AppConfigTerminal {
        font_family,
        font_size,
        line_height,
        cursor_style,
        colors,
        ..
    } = settings;
    let is_settled = use_signal(|| false);
    let screens = use_hook(Screens::here);
    let may_focus: bool = read(&walked, "mayFocus").unwrap_or(true);
    let settles = screens.clone();
    let arrives = screens.clone();
    let background = resolve_terminal_background(Some(&colors)).to_owned();
    let handle = use_terminal(TerminalOptions {
        session_id: session_id.clone(),
        font_family: Some(font_family),
        font_size: Some(font_size.get()),
        line_height: line_height.map(Number::get),
        cursor_style: cursor_style.known(),
        colors: Some(colors),
        shell_name: read(&walked, "shellName"),
        release_escape_when_pointer_outside: given(&walked, "releaseEscape"),
        paste_image_capability: read(&walked, "capability"),
        on_scrollback_settled: Some(Rc::new(move || {
            let _screens = settles.enter();
            told.call(("settled", Value::Null));
            let mut is_settled = is_settled;
            is_settled.set(true);
        })),
        may_take_arrival_focus: Some(Rc::new(
            move |site: ArrivalFocusSite, _: Option<&HtmlElement>| {
                let _screens = arrives.enter();
                told.call(("arrival", json!(site)));
                may_focus
            },
        )),
        link_browser: None,
    });
    let mut element = use_signal(|| None::<HtmlElement>);
    let init = handle.clone();
    let is_initialized = use_deferred_terminal_init(
        element(),
        (),
        move || init.init_terminal(),
        TerminalInitCallbacks::default(),
    );

    // The pane's first look at its size, as a tab that becomes active has it.
    let active = handle.clone();
    let is_there = Rc::clone(&is_initialized);
    use_effect_on(element().is_some(), move |&has_element| {
        if !has_element {
            return None;
        }
        let (first, late) = (active.clone(), active.clone());
        let (first_there, late_there) = (Rc::clone(&is_there), Rc::clone(&is_there));
        let frame = Frame::new(move || {
            if first_there.get() && !first.is_scrollback_pending() {
                first.fit();
            }
            if first_there.get() {
                told.call(("arrival", json!(ArrivalFocusSite::TabInit)));
                if may_focus {
                    first.focus();
                }
            }
        });
        let fit = Timeout::new(100, move || {
            if late_there.get() && !late.is_scrollback_pending() {
                late.fit();
            }
        });
        Some((frame, fit))
    });

    let (fits, flushes, settles) = (handle.clone(), handle.clone(), handle.clone());
    use_terminal_refit(
        element(),
        RefitOptions {
            enabled: true,
            defer_container_resize: given(&walked, "defersResize"),
            immediate_panel_resize: given(&walked, "immediateResize"),
        },
        RefitTerminal {
            is_initialized,
            fit: Rc::new(move || fits.fit()),
            flush_resize: Rc::new(move || flushes.flush_resize()),
            on_deferred_resize_settled: Some(Rc::new(move || {
                settles.reload_scrollback(ReloadOptions::KEEP_SIZE);
            })),
        },
    );

    let mut size = use_signal(|| given::<(f64, f64)>(&walked, "size"));
    let find = handle.find();
    let hears = Rc::clone(&find);
    let results = screens.clone();
    let _heard: Rc<Registration> = use_hook(move || {
        Rc::new(hears.on_results(Box::new(move |results_now| {
            let _screens = results.enter();
            told.call((
                "results",
                json!([results_now.result_index, results_now.result_count]),
            ));
        })))
    });
    let captures = Rc::clone(&use_terminal_page().captures);
    let acts = handle.clone();
    let act = use_callback(move |(name, value): (String, Value)| match name.as_str() {
        "read" => {
            let shown = captures.capture(session_id.as_deref());
            let grid = acts.dimensions();
            let has_keyboard = page::focused()
                .is_some_and(|focused| focused.closest(".xterm").is_ok_and(|of| of.is_some()));
            told.call((
                "screen",
                json!({
                    "grid": grid.map(|grid| [grid.cols, grid.rows]),
                    "lines": shown.as_ref().map(|shown| &shown.visible_lines),
                    "atBottom": shown.as_ref().map(|shown| shown.at_bottom),
                    "hasKeyboard": has_keyboard,
                    "isPending": acts.is_scrollback_pending(),
                }),
            ));
        }
        "size" => {
            if let Ok(next) = serde_json::from_value(value) {
                size.set(next);
            }
        }
        "fit" => acts.fit(),
        "focus" => acts.focus(),
        "paste" => {
            let is_pasted = acts.paste(value.as_str().unwrap_or_default());
            told.call(("pasted", is_pasted.into()));
        }
        "reload" => acts.reload_scrollback(ReloadOptions::default()),
        "suppress" => acts.set_suppressed(value == true),
        "older" => find.find(value.as_str().unwrap_or_default(), FindDirection::Older),
        "newer" => find.find(value.as_str().unwrap_or_default(), FindDirection::Newer),
        "clear" => find.clear(),
        "reach" => {
            let reach = find.read_reach();
            told.call(("reach", json!([reach.alternate, reach.lines])));
        }
        "history" if value == true => {
            let opened = find.open_history();
            screens.spawn(Box::pin(async move {
                let is_open = opened.await;
                told.call(("history", is_open.into()));
            }));
        }
        "history" => find.close_history(),
        other => tracing::error!(other, "the terminal does no such thing"),
    });
    use_hook(move || ACTS.write().replace(act));

    let (width, height) = size();
    let host = handle.element.clone();
    rsx! {
        div { "data-testid": "veil", if is_settled() { "settled" } else { "veiled" } }
        input { r#type: "text", "data-testid": "beside" }
        Portal {
            draw: move |portal: Vec<Attribute>| {
                let host = host.clone();
                rsx! {
                    div {
                        "data-terminal-host": "true",
                        class: "h-full w-full relative",
                        position: "fixed",
                        left: "24px",
                        top: "120px",
                        width: "{width}px",
                        height: "{height}px",
                        background_color: "{background}",
                        ..portal,
                        div {
                            class: "h-full w-full",
                            onmounted: move |event| {
                                host.keep(&event);
                                let mounted = host.get().and_then(|element| element.dyn_into().ok());
                                element.set(mounted);
                            },
                        }
                    }
                }
            },
        }
    }
}
