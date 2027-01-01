//! The bar that finds text in a terminal. `terminal.find` or the icon in the header of its window opens it.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::controls::header_action_button::{HeaderActionButton, HeaderActionSize};
use kangentic_ui_common::page::{
    self, ElementRef, WebEvent, use_document_capture, use_element_ref,
};
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CHEVRON_UP, X};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_text::terminal::terminal_find::{
    FindDirection, FindResults, FindSummary, TERMINAL_FIND_HIGHLIGHT_LIMIT, TerminalBufferReach,
    summarize_find_results,
};
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlInputElement, KeyboardEvent};

use crate::open::TerminalHandle;
use crate::terminals_page::use_terminals_page;

/// The conversation of an agent that draws on the whole screen, which the terminal has to fetch to search it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryState {
    None,
    Loading,
    Open,
}

/// Whether the event came from the pane this bar is in.
fn is_in_this_pane(pane: &ElementRef, event: &web_sys::Event) -> bool {
    let host = pane
        .get()
        .and_then(|pane| pane.closest("[data-terminal-host]").ok()?);
    host.is_some_and(|host| page::is_within(event, &host))
}

fn focus_input(input: &ElementRef) {
    if let Some(input) = input.get() {
        page::focus(&input);
    }
}

#[component]
pub fn TerminalFindBar(
    terminal: TerminalHandle,
    session_id: String,
    /// The element the terminal is in.
    pane: ElementRef,
) -> Element {
    let find_bars = use_terminals_page().find_bars().clone();
    let screens = Screens::here();
    let mut open = use_signal(|| false);
    let mut query = use_signal(String::new);
    let mut results = use_signal(|| None::<FindResults>);
    let mut reach = use_signal(TerminalBufferReach::default);
    let mut history = use_signal(|| HistoryState::None);
    let mut history_request = use_hook(|| CopyValue::new(0_u32));
    let input = use_element_ref();
    let find = terminal.find();
    // React ends the terminal before the bar that is in it, and the terminal then closes the conversation itself. Here
    // the bar goes first, so it asks once the terminal has gone.
    use_drop({
        let (find, screens) = (Rc::clone(&find), screens.clone());
        move || screens.spawn(async move { find.close_history() })
    });

    let open_bar = use_callback({
        let find = Rc::clone(&find);
        move |()| {
            let next_reach = find.read_reach();
            reach.set(next_reach);
            open.set(true);
            if !next_reach.alternate {
                return;
            }
            let request = history_request() + 1;
            history_request.set(request);
            history.set(HistoryState::Loading);
            let find = Rc::clone(&find);
            spawn(async move {
                let opened = find.open_history().await;
                if history_request() != request {
                    return;
                }
                history.set(if opened {
                    HistoryState::Open
                } else {
                    HistoryState::None
                });
                reach.set(find.read_reach());
            });
        }
    });
    let close_bar = use_callback({
        let find = Rc::clone(&find);
        move |()| {
            history_request += 1;
            find.close_history();
            find.clear();
            open.set(false);
            query.set(String::new());
            results.set(None);
            history.set(HistoryState::None);
            find.focus_terminal();
        }
    });
    let toggle = use_callback(move |()| {
        if open() {
            close_bar.call(());
        } else {
            open_bar.call(());
        }
    });
    use_effect_on(session_id.clone(), {
        let (find_bars, screens) = (find_bars.clone(), screens.clone());
        move |session_id| {
            find_bars.register(session_id, move || {
                let _screens = screens.enter();
                toggle.call(());
            })
        }
    });
    use_effect_on((session_id, open()), move |(session_id, open)| {
        find_bars.set_open(session_id, *open);
    });
    use_keybinding(
        "terminal.find",
        {
            let (input, screens) = (input.clone(), screens.clone());
            move |_| {
                let _screens = screens.enter();
                if !open() {
                    open_bar.call(());
                    return;
                }
                focus_input(&input);
                let input = input
                    .get()
                    .and_then(|input| input.dyn_into::<HtmlInputElement>().ok());
                if let Some(input) = input {
                    input.select();
                }
            }
        },
        KeybindingOptions {
            capture: true,
            when: Some(Rc::new({
                let pane = pane.clone();
                move |event| {
                    event
                        .page_event()
                        .is_some_and(|event| is_in_this_pane(&pane, event))
                }
            })),
            ..KeybindingOptions::default()
        },
    );
    use_effect_on(open(), {
        let input = input.clone();
        move |open| {
            if *open {
                focus_input(&input);
            }
        }
    });
    use_effect_on(open(), {
        let find = Rc::clone(&find);
        move |open| {
            open.then(|| {
                let stop_results = find.on_results(Box::new({
                    let (find, screens) = (Rc::clone(&find), screens.clone());
                    move |next| {
                        let _screens = screens.enter();
                        let (mut results, mut reach) = (results, reach);
                        results.set(Some(next));
                        reach.set(find.read_reach());
                    }
                }));
                let stop_buffer = find.on_buffer_change(Box::new({
                    let find = Rc::clone(&find);
                    move || {
                        let _screens = screens.enter();
                        let (mut reach, mut history) = (reach, history);
                        let next_reach = find.read_reach();
                        reach.set(next_reach);
                        if next_reach.alternate && history() == HistoryState::Open {
                            history.set(HistoryState::None);
                        }
                    }
                }));
                (stop_results, stop_buffer)
            })
        }
    });
    use_document_capture(open(), "keydown", move |event| {
        let is_composing = event
            .dyn_ref::<KeyboardEvent>()
            .is_some_and(KeyboardEvent::is_composing);
        if !page::is_key(&event, "Escape") || is_composing || !is_in_this_pane(&pane, &event) {
            return;
        }
        let layer = page::document().and_then(|document| {
            // Fails only for a selector that is none.
            document.query_selector("[data-dismissable-layer]").ok()?
        });
        if layer.is_some() {
            return;
        }
        event.prevent_default();
        event.stop_immediate_propagation();
        close_bar.call(());
    });

    if !open() {
        return rsx! {};
    }
    let reach = reach();
    let has_query = !query.read().is_empty();
    let summary = match results().filter(|_| has_query) {
        Some(results) => summarize_find_results(results, TERMINAL_FIND_HIGHLIGHT_LIMIT),
        None => FindSummary::None,
    };
    let loading_history = history() == HistoryState::Loading;
    let has_matches = has_query && summary != FindSummary::None;
    let no_matches = has_query && results().is_some() && !has_matches && !loading_history;
    let step = |direction: FindDirection| {
        let find = Rc::clone(&find);
        move |_: MouseEvent| find.find(&query.read(), direction)
    };
    let older = step(FindDirection::Older);
    let newer = step(FindDirection::Newer);
    rsx! {
        div {
            class: "absolute right-[18px] top-2 z-20 w-[360px] max-w-[calc(100%-26px)] rounded-lg border border-edge bg-surface-raised shadow-lg",
            role: "search",
            "aria-label": t!("Find in terminal"),
            "data-testid": "terminal-find-bar",
            "data-no-dismiss": "true",
            onmousedown: {
                let input = input.clone();
                move |event: MouseEvent| {
                    let target = event.web().and_then(|event| event.target());
                    let target = target.and_then(|target| target.dyn_into::<WebElement>().ok());
                    let control = target.and_then(|target| target.closest("input, button").ok()?);
                    if control.is_some() {
                        return;
                    }
                    event.prevent_default();
                    focus_input(&input);
                }
            },
            div { class: "flex h-8 items-center gap-1 pl-2.5 pr-[5px]",
                input {
                    onmounted: move |event| input.keep(&event),
                    r#type: "text",
                    value: "{query}",
                    oninput: {
                        let find = Rc::clone(&find);
                        move |event: FormEvent| {
                            query.set(event.value());
                            find.find(&event.value(), FindDirection::Older);
                        }
                    },
                    onkeydown: {
                        let find = Rc::clone(&find);
                        move |event: Event<KeyboardData>| {
                            if event.key() != Key::Enter {
                                return;
                            }
                            event.prevent_default();
                            let direction = if event.modifiers().shift() {
                                FindDirection::Newer
                            } else {
                                FindDirection::Older
                            };
                            find.find(&query.read(), direction);
                        }
                    },
                    placeholder: if loading_history {
                        t!("Loading conversation")
                    } else if reach.alternate {
                        t!("Find on screen")
                    } else {
                        t!("Find", context: "terminal find field")
                    },
                    "aria-label": t!("Find in terminal"),
                    spellcheck: "false",
                    autocomplete: "off",
                    class: "min-w-0 flex-1 bg-transparent text-sm text-fg placeholder:text-fg-faint focus:outline-none",
                    "data-testid": "terminal-find-input",
                }
                span {
                    "aria-live": "polite",
                    class: "mx-1 whitespace-nowrap text-xs text-fg-muted empty:hidden",
                    "data-testid": "terminal-find-count",
                    {count_label(summary, reach.alternate)}
                }
                HeaderActionButton {
                    icon: CHEVRON_UP,
                    onclick: older,
                    disabled: !has_matches,
                    tip: t!("Older match"),
                    size: HeaderActionSize::Small,
                    test_id: "terminal-find-older",
                }
                HeaderActionButton {
                    icon: CHEVRON_DOWN,
                    onclick: newer,
                    disabled: !has_matches,
                    tip: t!("Newer match"),
                    size: HeaderActionSize::Small,
                    test_id: "terminal-find-newer",
                }
                HeaderActionButton {
                    icon: X,
                    onclick: move |_| close_bar.call(()),
                    tip: t!("Close find"),
                    size: HeaderActionSize::Small,
                    test_id: "terminal-find-close",
                }
            }
            if no_matches {
                div {
                    role: "status",
                    class: "border-t border-edge/60 px-2.5 pb-1.5 pt-1 text-xs text-fg-muted",
                    "data-testid": "terminal-find-no-matches",
                    if reach.alternate {
                        {t!("No matches on screen")}
                    } else {
                        {
                            t!(
                                "{lineCount, plural, one {No matches in the last # line} other {No matches in the last # lines}}",
                                lineCount = reach.lines
                            )
                        }
                    }
                }
            }
        }
    }
}

/// Which match is shown, and of how many. Empty when there is none.
fn count_label(summary: FindSummary, is_alternate: bool) -> String {
    match summary {
        FindSummary::None => String::new(),
        FindSummary::Position { position, total } => {
            let (position, total) = (position.to_string(), total.to_string());
            if is_alternate {
                t!(
                    "{position} of {total} on screen",
                    position = position,
                    total = total
                )
            } else {
                t!("{position} of {total}", position = position, total = total)
            }
        }
        FindSummary::PastLimit { limit } => {
            let limit = limit.to_string();
            if is_alternate {
                t!("{limit}+ on screen", limit = limit)
            } else {
                t!("{limit}+", limit = limit)
            }
        }
        FindSummary::Total { total } => {
            let total = total.to_string();
            if is_alternate {
                t!("{total} on screen", total = total)
            } else {
                total
            }
        }
    }
}
