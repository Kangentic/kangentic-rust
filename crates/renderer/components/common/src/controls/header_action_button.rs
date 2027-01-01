use dioxus::prelude::*;
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_utils_text::look::tooltip::{shows_disabled_reason, tip_label};

use crate::Tooltip;
use crate::badges::pill::{Pill, PillShape, PillSize};
use crate::overlays::portal::Draw;
use crate::overlays::tooltip::TooltipRow;

/// An icon the button gives its size: `ComponentType<{ size?: number }>`.
#[derive(Clone, PartialEq)]
pub enum SizedIcon {
    Lucide(IconData),
    /// Anything else, drawn in the size it is given.
    Drawn(Draw<f64>),
}

impl From<IconData> for SizedIcon {
    fn from(icon: IconData) -> Self {
        Self::Lucide(icon)
    }
}

impl SizedIcon {
    pub fn drawn(draw: impl Fn(f64) -> Element + 'static) -> Self {
        Self::Drawn(draw.into())
    }

    pub fn show(&self, size: f64) -> Element {
        match self {
            Self::Lucide(icon) => rsx! {
                Icon { icon: icon.clone(), size }
            },
            Self::Drawn(draw) => draw.with(size),
        }
    }
}

/// What each click on a link does.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkTip {
    pub rows: Vec<TooltipRow>,
    pub destination: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeaderActionSize {
    #[default]
    Normal,
    Small,
}

const REST: &str = "bg-surface-hover/50 text-fg-muted hover:text-fg-secondary hover:bg-surface-hover border-transparent";
const ACTIVE: &str = "bg-accent/15 text-accent-fg border-accent/30";
const DISABLED: &str = "bg-surface-hover/20 text-fg-faint/50 border-transparent cursor-not-allowed";

/// A button of a task's or a panel's header: an icon, or an icon and a word.
#[component]
pub fn HeaderActionButton(
    #[props(into)] icon: SizedIcon,
    onclick: EventHandler<MouseEvent>,
    link_tip: Option<LinkTip>,
    #[props(default = true)] tip_enabled: bool,
    expanded: Option<bool>,
    #[props(into)] tip: String,
    keys: Option<String>,
    detail: Option<String>,
    /// Lines of its tooltip that each have a mark. A `link_tip` goes before them.
    #[props(default)]
    facts: Vec<TooltipRow>,
    disabled_reason: Option<String>,
    aria_label: Option<String>,
    label: Option<String>,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    test_id: Option<String>,
    #[props(default)] size: HeaderActionSize,
    #[props(default)] class: String,
) -> Element {
    let is_small = size == HeaderActionSize::Small;
    let square = match (label.as_deref(), is_small) {
        (Some(label), _) if !label.is_empty() => "",
        (_, true) => "!px-[5px]",
        (_, false) => "!min-w-0 !px-[9px]",
    };
    let shows_reason = shows_disabled_reason(disabled, disabled_reason.as_deref());
    let look = if disabled {
        DISABLED
    } else if active {
        ACTIVE
    } else {
        REST
    };
    let name = aria_label.or_else(|| label.is_none().then(|| tip.clone()));
    let text = tip_label(disabled, disabled_reason.as_deref(), Some(&tip)).to_owned();
    let (rows, destination) = match link_tip.filter(|_| !shows_reason) {
        Some(link) => (link.rows, Some(link.destination)),
        None if shows_reason => (Vec::new(), None),
        None => (facts, None),
    };
    let class = format!("flex-shrink-0 border transition-colors {look} {square} {class}");
    rsx! {
        Tooltip {
            label: text,
            keys: keys.filter(|_| !shows_reason),
            detail: detail.filter(|_| !shows_reason),
            rows,
            destination,
            enabled: tip_enabled,
            trigger_name: name.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                Pill {
                    shape: PillShape::Square,
                    size: if is_small { PillSize::Xs } else { PillSize::Md },
                    onclick,
                    disabled,
                    class: class.clone(),
                    "aria-label": name.clone(),
                    "aria-expanded": expanded.map(|expanded| expanded.to_string()),
                    "data-testid": test_id.clone(),
                    attributes: tip,
                    {icon.show(if is_small { 14.0 } else { 16.0 })}
                    {label.clone()}
                }
            },
        }
    }
}
