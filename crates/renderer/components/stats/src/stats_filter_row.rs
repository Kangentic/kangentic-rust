use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{OrUnknown, UsageCustomWindow, UsageTimePeriod};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::controls::button_group::{
    ButtonGroup, ButtonGroupOption, ButtonGroupSize,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::X;

use super::period_options::PERIOD_OPTIONS;
use super::stats_custom_range_picker::StatsCustomRangePicker;

/// The range of the dashboard: a period, months of one's own, or a day picked in a chart.
#[component]
pub fn StatsFilterRow(
    period: OrUnknown<UsageTimePeriod>,
    onperiodchange: EventHandler<UsageTimePeriod>,
    #[props(!optional)] custom_window: Option<UsageCustomWindow>,
    oncustomwindowapply: EventHandler<UsageCustomWindow>,
    oncustomwindowclear: EventHandler<()>,
    /// The picked day.
    #[props(!optional)]
    drill_label: Option<String>,
    ondrillclear: EventHandler<()>,
) -> Element {
    let options: Vec<_> = PERIOD_OPTIONS
        .iter()
        .map(|option| ButtonGroupOption {
            value: Some(option.value),
            label: option.label.show(),
        })
        .collect();
    // With months of one's own no period is pressed.
    let pressed = period.known().filter(|_| custom_window.is_none());
    let drill_label = drill_label.filter(|label| !label.is_empty());
    rsx! {
        div { class: "flex items-center gap-3 flex-wrap", "data-testid": "stats-filter-row",
            div { "data-testid": "stats-period-group",
                ButtonGroup {
                    options,
                    value: pressed,
                    onchange: move |period| {
                        if let Some(period) = period {
                            onperiodchange.call(period);
                        }
                    },
                    size: ButtonGroupSize::Sm,
                }
            }
            StatsCustomRangePicker {
                custom_window,
                onapply: oncustomwindowapply,
                onclear: oncustomwindowclear,
            }
            if let Some(drill_label) = drill_label {
                Tooltip {
                    label: t!("Back to the full range"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| ondrillclear.call(()),
                            class: "flex items-center gap-1.5 rounded-full border border-accent/60 bg-accent/10 px-2.5 py-1 text-xs text-fg cursor-pointer hover:bg-accent/20 transition-colors",
                            "data-testid": "stats-drill-chip",
                            ..tip,
                            {drill_label.clone()}
                            Icon { icon: X, size: 14.0, class: "text-fg-muted" }
                        }
                    },
                }
            }
        }
    }
}
