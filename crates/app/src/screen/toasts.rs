//! The toasts, until `ToastContainer` is ported: its card, its place and its countdown, with no hold under the
//! pointer and no line that shows how long it stays.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_board::board_page::use_board_page;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page::Timeout;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;
use kangentic_ui_stores::toasts::Toast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};

#[component]
pub fn ToastList() -> Element {
    let page = use_board_page();
    let toasts = use_store(page.toasts.store(), |state| state.toasts.clone());
    let gate = use_outside().overlay_gate();
    let is_covered = use_signal(|| gate.is_any_overlay_open());
    let _hearing = use_hook(|| {
        let screens = Screens::here();
        let asked = gate.clone();
        Rc::new(gate.subscribe(Rc::new(move || {
            let _here = screens.enter();
            let mut covered = is_covered;
            covered.set(asked.is_any_overlay_open());
        })))
    });
    let cards = toasts.iter().map(|toast| {
        rsx! {
            ToastCard { key: "{toast.id}", toast: toast.clone() }
        }
    });
    rsx! {
        div {
            role: "status",
            aria_live: "polite",
            inert: is_covered(),
            "data-toast-gate": if is_covered() { "closed" } else { "open" },
            class: "pointer-events-none fixed right-3 z-[60] flex flex-col items-end gap-2",
            style: "bottom: 40px",
            {cards}
        }
    }
}

#[component]
fn ToastCard(toast: Shared<Toast>) -> Element {
    let page = use_board_page();
    let close = {
        let (toasts, id) = (page.toasts.clone(), toast.id.clone());
        use_callback(move |()| {
            toasts.set(|state| state.dismiss_toast(&id));
        })
    };
    let (is_timed, duration) = (!toast.persistent, toast.remaining_ms.get());
    use_effect_on((toast.id.clone(), is_timed), move |(_, is_timed)| {
        #[expect(clippy::cast_possible_truncation, reason = "some seconds in milliseconds")]
        let wait = duration as i32;
        let screens = Screens::here();
        let end = move || {
            let _here = screens.enter();
            close.call(());
        };
        is_timed.then(|| Timeout::new(wait, end)).flatten()
    });
    let (variant, border) = match toast.variant {
        ToastVariant::Info => ("info", "border-accent/50"),
        ToastVariant::Success => ("success", "border-green-500/50"),
        ToastVariant::Warning => ("warning", "border-yellow-500/50"),
        ToastVariant::Error => ("error", "border-red-500/50"),
    };
    let clicks = if toast.on_open.is_some() {
        "pointer-events-auto cursor-pointer select-none hover:bg-surface-raised hover:shadow-2xl"
    } else {
        "pointer-events-none"
    };
    let (on_open, on_dismiss) = (toast.on_open.clone(), toast.on_dismiss.clone());
    let stays = toast.persistent && toast.action.is_some();
    rsx! {
        div {
            "data-testid": "toast",
            "data-toast-id": "{toast.id}",
            "data-variant": variant,
            "data-persistent": "{toast.persistent}",
            class: "relative max-w-[calc(100vw-1.5rem)] overflow-hidden rounded-md border bg-surface text-sm shadow-xl shadow-black/40 transition-all duration-[var(--toast-duration)] ease-out {border} {clicks}",
            style: "width: 380px",
            onclick: move |_| {
                if let Some(open) = &on_open {
                    open.run();
                    if !stays {
                        close.call(());
                    }
                }
            },
            div { class: "flex min-w-0 flex-col gap-1 pb-3 pl-3.5 pr-2.5 pt-2.5",
                div { class: "flex items-start justify-between gap-2",
                    span {
                        "data-testid": "toast-title",
                        class: "min-w-0 [overflow-wrap:anywhere] text-sm font-semibold text-fg",
                        "{toast.title}"
                    }
                    button {
                        r#type: "button",
                        "data-testid": "toast-dismiss",
                        aria_label: t!("Dismiss"),
                        class: "pointer-events-auto flex flex-shrink-0 p-0.5 text-fg-faint transition-colors hover:text-fg-tertiary",
                        onclick: move |event| {
                            event.stop_propagation();
                            if let Some(tell) = &on_dismiss {
                                tell.run();
                            }
                            close.call(());
                        },
                        Icon { icon: X, size: 14.0 }
                    }
                }
                span {
                    "data-testid": "toast-body",
                    class: "min-w-0 break-words text-[13px] leading-[19px] text-fg-muted",
                    "{toast.message}"
                }
                if let Some(action) = toast.action.clone() {
                    div { class: "flex justify-end pt-1",
                        button {
                            r#type: "button",
                            "data-testid": "toast-action",
                            class: "pointer-events-auto inline-flex h-[26px] items-center gap-1.5 whitespace-nowrap rounded-[5px] border border-edge-input bg-surface-hover/45 px-2.5 text-xs text-fg-secondary transition-colors hover:bg-surface-hover",
                            onclick: move |event| {
                                event.stop_propagation();
                                action.on_click.run();
                                close.call(());
                            },
                            "{action.label}"
                        }
                    }
                }
            }
        }
    }
}
