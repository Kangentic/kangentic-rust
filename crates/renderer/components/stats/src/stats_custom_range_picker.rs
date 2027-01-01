//! Picks a range of whole months. What it works out is in [`super::months`].

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::UsageCustomWindow;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::{Tooltip, page};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CALENDAR_RANGE, X};

use super::months::{Month, build_month_options, custom_window_label, last_month, window_between};
use kangentic_ui_settings_panel::settings::shared::{Select, SelectOption};

#[component]
pub fn StatsCustomRangePicker(
    /// The range that shows, if it is one of whole months.
    #[props(!optional)]
    custom_window: Option<UsageCustomWindow>,
    onapply: EventHandler<UsageCustomWindow>,
    onclear: EventHandler<()>,
) -> Element {
    let local = LocalTime::now();
    let mut open = use_signal(|| false);
    let this_month = || {
        Month::of(local.now, &local)
            .map(Month::value)
            .unwrap_or_default()
    };
    let mut from_value = use_signal(this_month);
    let mut to_value = use_signal(this_month);
    let trigger = page::use_element_ref();
    let popover = page::use_element_ref();
    use_popover_position(&trigger, &popover, open(), PopoverOptions::FIXED);
    page::use_outside_press(open(), [&popover, &trigger], move || open.set(false));
    page::use_escape(open(), move |event| {
        event.stop_propagation();
        open.set(false);
    });

    let open_picker = use_callback(move |()| {
        let local = LocalTime::now();
        if let Some(custom_window) = custom_window {
            if let Some(first) = Month::of(custom_window.since_ms.get(), &local) {
                from_value.set(first.value());
            }
            if let Some(last) = last_month(&custom_window, &local) {
                to_value.set(last.value());
            }
        }
        open.set(true);
    });
    let apply = move |_| {
        let months = Month::parse(&from_value.peek()).zip(Month::parse(&to_value.peek()));
        if let Some(picked) =
            months.and_then(|(from, to)| window_between(from, to, &LocalTime::now()))
        {
            onapply.call(picked);
        }
        open.set(false);
    };
    let options: Vec<SelectOption> = build_month_options(&local)
        .into_iter()
        .map(|option| SelectOption::new(option.value, option.label))
        .collect();
    let picker = match custom_window {
        Some(custom_window) => rsx! {
            span { class: "flex items-center rounded-full border border-accent/60 bg-accent/10 text-xs text-fg",
                button {
                    onmounted: {
                        let trigger = trigger.clone();
                        move |event| trigger.keep(&event)
                    },
                    r#type: "button",
                    onclick: move |_| open_picker.call(()),
                    class: "flex items-center gap-1.5 pl-2.5 py-1 cursor-pointer hover:text-fg transition-colors",
                    "data-testid": "stats-custom-trigger",
                    Icon { icon: CALENDAR_RANGE, size: 14.0, class: "text-fg-muted" }
                    {custom_window_label(&custom_window, &local)}
                }
                Tooltip {
                    label: t!("Clear custom range"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onclear.call(()),
                            class: "pl-1.5 pr-2 py-1 cursor-pointer text-fg-muted hover:text-fg transition-colors",
                            aria_label: t!("Clear custom range"),
                            "data-testid": "stats-custom-clear",
                            ..tip,
                            Icon { icon: X, size: 14.0 }
                        }
                    },
                }
            }
        },
        None => rsx! {
            Tooltip {
                label: t!("Pick a custom month range"),
                enabled: !open(),
                draw: move |tip: Vec<Attribute>| {
                    let trigger = trigger.clone();
                    rsx! {
                        button {
                            onmounted: move |event| trigger.keep(&event),
                            r#type: "button",
                            onclick: move |_| open_picker.call(()),
                            class: "flex items-center gap-1.5 rounded-full border border-edge px-2.5 py-1 text-xs text-fg-secondary cursor-pointer hover:text-fg hover:bg-surface-hover/40 transition-colors",
                            "data-testid": "stats-custom-trigger",
                            ..tip,
                            Icon { icon: CALENDAR_RANGE, size: 14.0 }
                            {t!("Custom", context: "Date range")}
                        }
                    }
                },
            }
        },
    };
    rsx! {
        div { class: "relative",
            {picker}
            OverlayPopover {
                open: open(),
                popover,
                portal: true,
                class: "fixed z-[2147483646] bg-surface-raised border border-edge rounded-lg shadow-xl p-3 min-w-[220px]",
                div { class: "flex flex-col gap-2",
                    label { class: "flex items-center justify-between gap-3 text-xs text-fg-secondary",
                        {t!("From")}
                        Select {
                            value: from_value(),
                            options: options.clone(),
                            onchange: move |value| from_value.set(value),
                            wrapper_class: "relative w-32",
                            chevron_size: 14.0,
                            "data-testid": "stats-custom-from",
                        }
                    }
                    label { class: "flex items-center justify-between gap-3 text-xs text-fg-secondary",
                        {t!("To")}
                        Select {
                            value: to_value(),
                            options,
                            onchange: move |value| to_value.set(value),
                            wrapper_class: "relative w-32",
                            chevron_size: 14.0,
                            "data-testid": "stats-custom-to",
                        }
                    }
                    button {
                        r#type: "button",
                        onclick: apply,
                        class: "mt-1 rounded-md bg-accent/15 border border-accent/40 px-2.5 py-1 text-xs font-medium text-fg cursor-pointer hover:bg-accent/25 transition-colors",
                        "data-testid": "stats-custom-apply",
                        {t!("Apply")}
                    }
                }
            }
        }
    }
}
