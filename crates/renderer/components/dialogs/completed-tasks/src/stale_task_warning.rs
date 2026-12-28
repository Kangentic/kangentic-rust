use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::Tooltip;

const HOUR_MS: f64 = 1000.0 * 60.0 * 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgeLevel {
    Fresh,
    Aging,
    Stale,
}

impl AgeLevel {
    fn of(archived_at: &str, now: f64) -> Self {
        // A time that cannot be read is no number in the original, and no number is less than 24.
        let hours_ago = js::parse_date(archived_at, &TimeZone::system())
            .map_or(f64::NAN, |archived_at| (now - archived_at as f64) / HOUR_MS);
        if hours_ago < 24.0 {
            Self::Fresh
        } else if hours_ago < 24.0 * 7.0 {
            Self::Aging
        } else {
            Self::Stale
        }
    }
}

/// A dot beside the time a task was finished, once its agent may have thrown the conversation away.
#[component]
pub fn StaleTaskWarning(
    archived_at: String,
    /// When it is drawn, in milliseconds since 1970. Each drawing of the list says it again.
    now: f64,
) -> Element {
    let (color, tooltip) = match AgeLevel::of(&archived_at, now) {
        AgeLevel::Fresh => return VNode::empty(),
        AgeLevel::Aging => ("bg-yellow-400/70", t!("Session may need to be re-created")),
        AgeLevel::Stale => ("bg-fg-disabled", t!("Session may be expired")),
    };
    rsx! {
        Tooltip {
            label: tooltip,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "inline-block w-1.5 h-1.5 rounded-full {color} mr-1.5 flex-shrink-0",
                    ..tip,
                }
            },
        }
    }
}
