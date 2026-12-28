//! What a pane with no address shows.

use dioxus::prelude::*;
use kangentic_i18n::{Message, Piece, msg, pieces, t};
use kangentic_shared_domain::js::trim;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_RIGHT, GLOBE};
use kangentic_ui_stores_board::screen::use_effect_on;
use url::Url;

use crate::app::use_browser_app;

/// The address a person typed as a full one, with `http://` before a bare host. `None` when it is empty or
/// cannot be read.
#[must_use]
pub fn normalize_url(input: &str) -> Option<String> {
    let typed = trim(input);
    if typed.is_empty() {
        return None;
    }
    let starts_with = |scheme: &str| {
        typed
            .get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    let parsed = if starts_with("http://") || starts_with("https://") {
        Url::parse(typed)
    } else {
        Url::parse(&format!("http://{typed}"))
    };
    parsed.ok().map(String::from)
}

struct QuickPick {
    /// What the button says, and with `http://` before it where it goes.
    label: &'static str,
    hint: Hint,
}

/// Names of frameworks stay as they are. A hint with a word of prose is a message.
enum Hint {
    Names(&'static str),
    Message(Message),
}

impl Hint {
    fn show(&self) -> String {
        match self {
            Self::Names(names) => (*names).to_owned(),
            Self::Message(message) => message.show(),
        }
    }
}

/// The ports most dev servers use.
const QUICK_PICKS: [QuickPick; 4] = [
    QuickPick {
        label: "localhost:3000",
        hint: Hint::Names("Next.js, Express, CRA"),
    },
    QuickPick {
        label: "localhost:5173",
        hint: Hint::Names("Vite"),
    },
    QuickPick {
        label: "localhost:4321",
        hint: Hint::Names("Astro"),
    },
    QuickPick {
        label: "localhost:8080",
        hint: Hint::Message(msg!("Webpack, generic")),
    },
];

/// Not part of the text, so that nobody translates it.
const WSL_HOSTNAME_COMMAND: &str = "wsl hostname -I";

/// Asks for an address, or offers a few.
#[component]
pub fn BrowserEmptyState(onsubmit: EventHandler<String>) -> Element {
    let app = use_browser_app();
    let is_windows = app.is_windows;
    let mut value = use_signal(String::new);
    let mut is_invalid = use_signal(|| false);
    let input = use_element_ref();
    // An agent can open this too, so it takes the keyboard from nothing the user types in.
    use_effect_on((), {
        let input = input.clone();
        move |()| {
            if app.keyboard.focus_is_in_typing_surface() {
                return;
            }
            if let Some(input) = input.get() {
                page::focus(&input);
            }
        }
    });
    let submit = use_callback(move |typed: String| {
        let address = normalize_url(&typed);
        is_invalid.set(address.is_none());
        if let Some(address) = address {
            onsubmit.call(address);
        }
    });
    rsx! {
        div {
            class: "flex flex-col items-center justify-center h-full px-6 py-8 bg-surface overflow-y-auto",
            "data-testid": "browser-empty-state",
            div { class: "flex flex-col items-center gap-4 max-w-md w-full",
                div { class: "p-4 rounded-full bg-gradient-to-br from-accent/20 to-accent/5 border border-accent/20 text-accent-fg",
                    Icon { icon: GLOBE, size: 32.0, stroke_width: 1.5 }
                }
                div { class: "flex flex-col items-center gap-1.5 text-center",
                    h3 { class: "text-base font-semibold text-fg", {t!("Open a URL to preview")} }
                    p { class: "text-xs text-fg-muted leading-relaxed max-w-sm",
                        {t!("Local dev server, staging, production, or any http(s) page. This task remembers where you were; other tasks keep their own.")}
                    }
                }
                form {
                    onsubmit: move |event| {
                        event.prevent_default();
                        let typed = value.peek().clone();
                        submit.call(typed);
                    },
                    class: "flex w-full gap-2 mt-1",
                    input {
                        onmounted: move |event| input.keep(&event),
                        r#type: "text",
                        value: value(),
                        oninput: move |event| value.set(event.value()),
                        placeholder: t!("https://example.com or localhost:5173"),
                        spellcheck: "false",
                        class: "flex-1 bg-surface-input text-fg text-sm px-3 py-2 rounded border border-edge-input focus:outline-none focus:border-accent focus:ring-1 focus:ring-accent/30 transition-colors",
                        "data-testid": "browser-empty-state-input",
                    }
                    button {
                        r#type: "submit",
                        class: "flex items-center gap-1.5 px-3 py-2 text-xs font-medium text-accent-on bg-accent-emphasis hover:bg-accent rounded transition-colors",
                        "data-testid": "browser-empty-state-open",
                        {t!("Open", context: "Action")}
                        Icon { icon: ARROW_RIGHT, size: 14.0 }
                    }
                }
                if is_invalid() {
                    p { class: "text-[11px] text-red-400 -mt-1 self-start",
                        {t!("Enter a valid http:// or https:// URL.")}
                    }
                }
                // Windows does not always reach a server that listens on the loopback of WSL.
                if is_windows {
                    p { class: "text-[11px] text-fg-faint leading-relaxed self-start", {wsl_hint()} }
                }
                div { class: "flex flex-col items-stretch gap-2 w-full mt-2",
                    span { class: "text-[11px] uppercase tracking-wider text-fg-faint font-medium", {t!("Quick picks")} }
                    div { class: "grid grid-cols-2 gap-1.5",
                        for QuickPick { label , hint } in &QUICK_PICKS {
                            button {
                                key: "{label}",
                                r#type: "button",
                                onclick: move |_| submit.call(format!("http://{label}")),
                                class: "flex flex-col items-start gap-0.5 px-3 py-2 rounded border border-edge-input bg-surface-input/50 hover:bg-surface-hover hover:border-accent/40 text-left transition-colors group",
                                "data-testid": "browser-quick-pick-{label}",
                                span { class: "text-xs font-mono text-fg group-hover:text-fg", {*label} }
                                span { class: "text-[11px] text-fg-muted truncate w-full", {hint.show()} }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn wsl_hint() -> Element {
    let hint = t!(
        "On Windows: if your dev server runs in WSL and `localhost` does not connect, run <0>{WSL_HOSTNAME_COMMAND}</0> and use that IP instead.",
        WSL_HOSTNAME_COMMAND = WSL_HOSTNAME_COMMAND
    );
    let shown = pieces(&hint).into_iter().map(|piece| match piece {
        Piece::Text(text) => rsx! {
            {text}
        },
        Piece::Element { .. } => rsx! {
            code { class: "px-1 py-0.5 rounded bg-surface-input text-[11px]", {WSL_HOSTNAME_COMMAND} }
        },
    });
    rsx! {
        {shown}
    }
}
