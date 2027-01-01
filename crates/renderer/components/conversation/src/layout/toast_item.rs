//! One toast: `ToastItem.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::Number;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{Frame, Timeout, use_element_ref};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_kit::icon::{BUG, CHECK, COPY, DOWNLOAD, LIST, LOCK, ROTATE_CW, SETTINGS, X};
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::{Toast, ToastActionIcon};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::use_effect_on;

use crate::app::use_layout_app;
use crate::page::{self, GrowingLine};

const AGE_TICK_MS: u32 = 30_000;
const TOAST_WIDTH_PX: u32 = 380;
/// How long after it started to leave it is gone, for a page that tells of no transition.
const EXIT_FALLBACK_MS: i32 = 1000;
const COPY_FEEDBACK_MS: i32 = 1500;
const REDUCED_MOTION_STEP_MS: f64 = 1000.0;

struct VariantStyle {
    name: &'static str,
    border: &'static str,
    track: &'static str,
    fill: &'static str,
    icon: &'static str,
}

const fn style_of(variant: ToastVariant) -> VariantStyle {
    match variant {
        ToastVariant::Info => VariantStyle {
            name: "info",
            border: "border-accent/50",
            track: "bg-accent/20",
            fill: "bg-accent",
            icon: "text-accent",
        },
        ToastVariant::Success => VariantStyle {
            name: "success",
            border: "border-green-500/50",
            track: "bg-green-500/20",
            fill: "bg-green-500",
            icon: "text-green-500",
        },
        ToastVariant::Warning => VariantStyle {
            name: "warning",
            border: "border-yellow-500/50",
            track: "bg-yellow-500/20",
            fill: "bg-yellow-500",
            icon: "text-yellow-500",
        },
        ToastVariant::Error => VariantStyle {
            name: "error",
            border: "border-red-500/50",
            track: "bg-red-500/20",
            fill: "bg-red-500",
            icon: "text-red-500",
        },
    }
}

const fn action_icon(icon: ToastActionIcon) -> IconData {
    match icon {
        ToastActionIcon::Review => LIST,
        ToastActionIcon::Settings => SETTINGS,
        ToastActionIcon::Retry => ROTATE_CW,
        ToastActionIcon::Update => DOWNLOAD,
        ToastActionIcon::Lock => LOCK,
    }
}

/// What a browser makes of a time for `setTimeout`: no fraction, and the lowest 32 bits. More than 24 days wrap around.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a browser drops the fraction and the higher bits as well"
)]
fn timer_ms(milliseconds: Number) -> i32 {
    const ALL: f64 = 4_294_967_296.0;
    milliseconds.get().trunc().rem_euclid(ALL) as i64 as i32
}

/// How long ago what the toast tells of happened.
#[component]
fn ToastAge(since: String) -> Element {
    let now = use_layout_app().elsewhere.use_now(AGE_TICK_MS);
    let age = LocalTime::at(now).format_time_ago(since.as_str());
    if age.is_empty() {
        return VNode::empty();
    }
    rsx! {
        span {
            "data-testid": "toast-age",
            class: "flex-shrink-0 whitespace-nowrap rounded-full border border-edge px-[7px] text-[11px] leading-4 text-fg-muted",
            {age}
        }
    }
}

/// The line that fills up until the toast closes.
#[component]
fn CountdownLine(toast: Shared<Toast>) -> Element {
    let clock = Rc::clone(&use_layout_app().clock);
    let fill = use_element_ref();
    let line = use_hook(|| Rc::new(RefCell::new(None::<GrowingLine>)));
    let style = style_of(toast.variant);
    use_effect_on(toast.duration_ms, {
        let (fill, line) = (fill.clone(), Rc::clone(&line));
        move |duration_ms| {
            let duration_ms = duration_ms.get();
            let easing = if page::motion_reduced() {
                let steps = (duration_ms / REDUCED_MOTION_STEP_MS).ceil().max(1.0);
                format!("steps({steps}, end)")
            } else {
                "linear".to_owned()
            };
            line.take();
            let fill = fill.get().filter(|_| duration_ms > 0.0);
            line.replace(fill.and_then(|fill| GrowingLine::new(&fill, duration_ms, &easing)));
        }
    });
    use_effect_on(toast, move |toast| {
        if let Some(line) = &*line.borrow() {
            let gone = toast.duration_ms - toast.countdown_remaining(clock.now().into());
            line.show(gone.get(), toast.running_since.is_some());
        }
    });
    rsx! {
        div {
            class: "absolute inset-x-0 bottom-0 h-0.5 {style.track}",
            "data-testid": "toast-countdown",
            div {
                onmounted: move |event| fill.keep(&event),
                class: "h-full w-full origin-left {style.fill}",
                style: "transform:scaleX(0)",
            }
        }
    }
}

#[component]
pub fn ToastItem(
    toast: Shared<Toast>,
    on_dismiss: Callback<String>,
    /// Whether the card and its button take clicks. While a dialog is open they do not. The X and Copy always do.
    interactive: bool,
) -> Element {
    let app = use_layout_app();
    let mut visible = use_signal(|| false);
    let mut exiting = use_signal(|| false);
    let mut copied = use_signal(|| false);
    let card = use_element_ref();
    use_effect_on((), {
        let card = card.clone();
        move |()| {
            Frame::new(move || {
                // React draws after this frame. Dioxus draws in it, and a card the browser has not placed yet has
                // nothing to fade in from.
                let _ = card.get().map(|card| card.client_height());
                visible.set(true);
            })
        }
    });
    use_effect_on(toast.clone(), {
        let clock = Rc::clone(&app.clock);
        move |toast| {
            let runs = !toast.persistent && toast.running_since.is_some();
            let left = timer_ms(toast.countdown_remaining(clock.now().into()));
            runs.then(|| Timeout::new(left, move || exiting.set(true)))
        }
    });
    let is_exiting = exiting();
    use_effect_on(
        (is_exiting, on_dismiss, toast.id.clone()),
        |(is_exiting, on_dismiss, id)| {
            let (on_dismiss, id) = (*on_dismiss, id.clone());
            is_exiting.then(|| Timeout::new(EXIT_FALLBACK_MS, move || on_dismiss.call(id)))
        },
    );
    let is_copied = copied();
    use_effect_on(is_copied, move |is_copied| {
        is_copied.then(|| Timeout::new(COPY_FEEDBACK_MS, move || copied.set(false)))
    });

    let reported_line = t!("This issue has been automatically reported to Kangentic");
    let title_tag = toast.title_tag.as_ref().filter(|tag| !tag.is_empty());
    let since = toast.since.as_ref().filter(|since| !since.is_empty());
    let title = title_tag.map_or_else(
        || toast.title.clone(),
        |tag| format!("{} {tag}", toast.title),
    );
    let copy_text = if toast.reported {
        format!("{title}\n{}\n{reported_line}", toast.message)
    } else {
        format!("{title}\n{}", toast.message)
    };
    let copy = use_callback(move |()| {
        let written = page::copy_text(&copy_text);
        spawn(async move {
            if written.await {
                copied.set(true);
            }
        });
    });
    let dismiss = {
        let toast = toast.clone();
        move |_| {
            if !exiting() {
                if let Some(dismissed) = &toast.on_dismiss {
                    dismissed.run();
                }
                exiting.set(true);
            }
        }
    };

    let opens = toast.on_open.is_some() && interactive;
    let open = {
        let toast = toast.clone();
        move |event: MouseEvent| {
            let Some(open) = toast.on_open.as_ref().filter(|_| opens) else {
                return;
            };
            if page::is_in_button(&event) {
                return;
            }
            open.run();
            if toast.action.is_none() {
                exiting.set(true);
            }
        }
    };
    let id = toast.id.clone();
    // `interactivity` takes the button out of reach of the keyboard too, and the X beside it stays in reach.
    let action_class = if interactive {
        "pointer-events-auto"
    } else {
        "pointer-events-none opacity-50 [interactivity:inert]"
    };
    let style = style_of(toast.variant);
    let press_class = if opens {
        "pointer-events-auto cursor-pointer select-none hover:bg-surface-raised hover:shadow-2xl"
    } else {
        "pointer-events-none"
    };
    let place_class = if visible() && !is_exiting {
        "translate-y-0 opacity-100"
    } else {
        "translate-y-2 opacity-0"
    };
    rsx! {
        div {
            onmounted: move |event| card.keep(&event),
            "data-testid": "toast",
            "data-toast-id": toast.id.clone(),
            "data-variant": style.name,
            "data-persistent": if toast.persistent { "true" } else { "false" },
            // As in the original, the end of any transition inside of it counts, such as that of a button's color.
            ontransitionend: move |_| {
                if exiting() {
                    on_dismiss.call(id.clone());
                }
            },
            onclick: open,
            style: "width:{TOAST_WIDTH_PX}px",
            class: "relative max-w-[calc(100vw-1.5rem)] overflow-hidden rounded-md border bg-surface text-sm shadow-xl shadow-black/40 transition-all duration-[var(--toast-duration)] ease-out {style.border} {press_class} {place_class}",
            div { class: "flex min-w-0 flex-col gap-1 pb-3 pl-3.5 pr-2.5 pt-2.5",
                // The title goes on over more lines. What is beside it stays on the first.
                div { class: "flex min-w-0 items-center gap-2",
                    span {
                        class: "min-w-0 [overflow-wrap:anywhere] text-sm font-semibold text-fg",
                        "data-testid": "toast-title",
                        {toast.title.clone()}
                    }
                    if let Some(tag) = title_tag {
                        span { class: "flex h-5 shrink-0 items-center self-start",
                            {app.elsewhere.version_tag(tag, "toast-title-tag")}
                        }
                    }
                    if let Some(since) = since {
                        span { class: "flex h-5 shrink-0 items-center self-start",
                            ToastAge { since: since.clone() }
                        }
                    }
                    span { class: "flex-1" }
                    span {
                        class: "flex h-5 shrink-0 items-center gap-2 self-start",
                        // The keyboard stays in the field where somebody types.
                        onmousedown: move |event| event.prevent_default(),
                        if toast.variant == ToastVariant::Error {
                            CopyButton { is_copied, oncopy: copy }
                        }
                        button {
                            r#type: "button",
                            onclick: dismiss,
                            "data-testid": "toast-dismiss",
                            "aria-label": t!("Dismiss"),
                            class: "pointer-events-auto flex flex-shrink-0 p-0.5 text-fg-faint transition-colors hover:text-fg-tertiary",
                            Icon { icon: X, size: 14.0 }
                        }
                    }
                }
                span {
                    class: "min-w-0 break-words text-[13px] leading-[19px] text-fg-muted",
                    "data-testid": "toast-body",
                    {toast.message.clone()}
                }
                if toast.reported {
                    span {
                        class: "mt-1 flex min-w-0 items-center gap-1.5 border-t border-edge pt-2 text-xs leading-4 text-fg-muted",
                        "data-testid": "toast-reported",
                        Icon {
                            icon: BUG,
                            size: 13.0,
                            "aria-hidden": "true",
                            class: "flex-shrink-0 {style.icon}",
                        }
                        span { class: "min-w-0", {reported_line} }
                    }
                }
                if let Some(action) = toast.action.clone() {
                    div { class: "mt-1.5 flex items-center justify-end gap-2",
                        Tooltip {
                            label: action.tip.clone().unwrap_or_default(),
                            draw: move |tip: Vec<Attribute>| {
                                let pressed = action.on_click.clone();
                                rsx! {
                                    button {
                                        r#type: "button",
                                        onclick: move |_| pressed.run(),
                                        "data-testid": "toast-action",
                                        class: "{action_class} inline-flex h-[26px] items-center gap-1.5 whitespace-nowrap rounded-[5px] border border-edge-input bg-surface-hover/45 px-2.5 text-xs text-fg-secondary transition-colors hover:bg-surface-hover",
                                        ..tip,
                                        if let Some(icon) = action.icon {
                                            Icon { icon: action_icon(icon), size: 13.0, "aria-hidden": "true" }
                                        }
                                        {action.label.clone()}
                                    }
                                }
                            },
                        }
                    }
                }
            }
            if !toast.persistent {
                CountdownLine { toast: toast.clone() }
            }
        }
    }
}

/// Copies the text of an error.
#[component]
fn CopyButton(is_copied: bool, oncopy: Callback<()>) -> Element {
    let label = if is_copied {
        t!("Message copied")
    } else {
        t!("Copy message")
    };
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| oncopy(()),
                    "data-testid": "toast-copy",
                    "aria-label": label.clone(),
                    class: "pointer-events-auto flex flex-shrink-0 p-0.5 text-fg-faint transition-colors hover:text-fg-tertiary",
                    ..tip,
                    if is_copied {
                        Icon { icon: CHECK, size: 14.0, class: "text-green-500" }
                    } else {
                        Icon { icon: COPY, size: 14.0 }
                    }
                }
            },
        }
    }
}
