//! What every tooltip shares: its timing, its place, what a screen reader hears, its classes, and the
//! rule that one tip shows at a time. Drawing one is the tooltip component's work.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::js::is_space;

/// Every tip: fixed above everything, never hit by the pointer.
pub const TIP_BASE_CLASS: &str =
    "pointer-events-none fixed left-0 top-0 z-[2147483646] rounded-md text-xs shadow-tooltip";
/// The label shape: inverted, wrapping at 280px (or the window, if narrower).
pub const LABEL_TIP_CLASS: &str =
    "w-max max-w-[min(280px,calc(100vw-16px))] bg-fg px-2 py-1 leading-4 text-surface";
/// The label shape's row: the optional icon, the text, then the key chips.
pub const LABEL_TIP_ROW_CLASS: &str = "flex items-start gap-1.5";
pub const LABEL_TIP_TEXT_CLASS: &str = "min-w-0 whitespace-pre-line break-words";
pub const TIP_KEYS_CLASS: &str = "ml-1 flex shrink-0 items-center gap-0.5 self-center";
pub const KEY_CHIP_CLASS: &str = "inline-flex h-4 min-w-4 items-center justify-center rounded-[3px] border border-tooltip-chip-edge bg-tooltip-chip px-1 font-sans text-[11px] font-medium leading-none text-surface";
/// The stacked shape: an optional head line, a rule, then one row per action with its key chips at the
/// right. The rule runs edge to edge, so the padding is the parts'.
pub const STACK_TIP_CLASS: &str =
    "flex w-max max-w-[min(480px,calc(100vw-16px))] flex-col bg-fg leading-4 text-surface";
pub const STACK_TIP_HEAD_CLASS: &str = "truncate px-2 py-1 text-tooltip-muted";
/// The same head with a mark before it, the text still cut with an ellipsis.
pub const STACK_TIP_HEAD_WITH_ICON_CLASS: &str =
    "flex min-w-0 items-center gap-1.5 px-2 py-1 text-tooltip-muted";
/// A stacked tip that names a link's destination: the name on top, the address muted under it.
pub const STACK_TIP_TITLE_CLASS: &str = "truncate px-2 pt-1";
pub const STACK_TIP_DESTINATION_CLASS: &str = "truncate px-2 pb-1 text-tooltip-muted";
pub const STACK_TIP_RULE_CLASS: &str = "h-px shrink-0 bg-tooltip-chip-edge/40";
pub const STACK_TIP_ROWS_CLASS: &str =
    "grid grid-cols-[auto_auto] items-center gap-x-4 gap-y-1 px-2 py-1";
/// A stacked tip of facts, not actions: each row led by its mark, in one column.
pub const STACK_TIP_FACTS_HEAD_CLASS: &str = "flex items-center gap-1.5 px-2 py-1";
pub const STACK_TIP_FACTS_CLASS: &str =
    "grid grid-cols-[auto_1fr] items-center gap-x-1.5 gap-y-1 px-2 py-1";
pub const STACK_TIP_ROW_KEYS_CLASS: &str = "flex items-center gap-0.5 justify-self-end";

/// How long the pointer rests before a cold tip opens.
pub const TOOLTIP_DWELL_MS: f64 = 400.0;
/// After a tip closes by pointer leave or blur, the next one opens at once for this long.
pub const TOOLTIP_WARM_MS: f64 = 300.0;
/// Gap between the trigger and the tip.
pub const TIP_OFFSET: f64 = 8.0;
/// The least distance a tip keeps from the window's edge.
pub const VIEWPORT_PADDING: f64 = 8.0;

/// The box a tip points at, in viewport pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TipAnchor {
    pub left: f64,
    pub top: f64,
    pub bottom: f64,
    pub width: f64,
}

/// The size of a tip, or of the window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TipSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TipSide {
    Above,
    Below,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TipPlacement {
    pub left: f64,
    pub top: f64,
    pub side: TipSide,
}

/// `high` falls below `low` for a tip wider than the window. The low edge wins, so the text's start shows.
fn clamp(value: f64, low: f64, high: f64) -> f64 {
    low.max(value.min(low.max(high)))
}

/// Centered over the trigger and kept inside the window: above, or below when there is no room above.
///
/// `prefers_right` is for a control in a stack along the window's left edge, where a tip above or below
/// would cover the next control. It goes back to above, then below, when there is no room at the right.
#[must_use]
pub fn place_tip(
    anchor: TipAnchor,
    size: TipSize,
    viewport: TipSize,
    prefers_right: bool,
) -> TipPlacement {
    let lowest = viewport.height - size.height - VIEWPORT_PADDING;
    let beside = anchor.left + anchor.width + TIP_OFFSET;
    if prefers_right && beside + size.width <= viewport.width - VIEWPORT_PADDING {
        let centered = anchor.top + (anchor.bottom - anchor.top) / 2.0 - size.height / 2.0;
        return TipPlacement {
            left: beside,
            top: clamp(centered, VIEWPORT_PADDING, lowest),
            side: TipSide::Right,
        };
    }
    let left = clamp(
        anchor.left + anchor.width / 2.0 - size.width / 2.0,
        VIEWPORT_PADDING,
        viewport.width - size.width - VIEWPORT_PADDING,
    );
    let above = anchor.top - TIP_OFFSET - size.height;
    if above >= VIEWPORT_PADDING {
        return TipPlacement {
            left,
            top: above,
            side: TipSide::Above,
        };
    }
    let lowest = viewport.height - VIEWPORT_PADDING - size.height;
    TipPlacement {
        left,
        top: VIEWPORT_PADDING.max((anchor.bottom + TIP_OFFSET).min(lowest)),
        side: TipSide::Below,
    }
}

fn normalize(text: &str) -> String {
    let words: Vec<&str> = text
        .split(is_space)
        .filter(|word| !word.is_empty())
        .collect();
    words.join(" ").to_lowercase()
}

/// Whether the tip's label only repeats the name the trigger already announces.
#[must_use]
pub fn repeats_trigger_name(label: &str, trigger_name: Option<&str>) -> bool {
    trigger_name.is_some_and(|name| normalize(label) == normalize(name))
}

/// What a screen reader hears beyond the trigger's own name. Empty when the tip adds nothing.
#[must_use]
pub fn tip_description(label: &str, read_label: bool, combo: &str, detail: Option<&str>) -> String {
    let first = match (read_label, combo) {
        (false, combo) => combo.to_owned(),
        (true, "") => label.to_owned(),
        (true, combo) => format!("{label} ({combo})"),
    };
    let parts = [first.as_str(), detail.unwrap_or_default()];
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join("\n")
}

/// Whether a control shows why it is off: it is disabled and has a reason. An empty reason is none.
#[must_use]
pub fn shows_disabled_reason(disabled: bool, disabled_reason: Option<&str>) -> bool {
    disabled && disabled_reason.is_some_and(|reason| !reason.is_empty())
}

/// The text a control's tip shows: why it is off while that applies, otherwise its own tip. Empty keeps
/// the tip shut.
#[must_use]
pub fn tip_label<'text>(
    disabled: bool,
    disabled_reason: Option<&'text str>,
    tip: Option<&'text str>,
) -> &'text str {
    if shows_disabled_reason(disabled, disabled_reason) {
        disabled_reason.unwrap_or_default()
    } else {
        tip.unwrap_or_default()
    }
}

/// Closes a tip that another one replaces. Each tip makes one and keeps it, since it is also its name.
pub type CloseTip = Rc<dyn Fn()>;

/// The one place a tip can show in. The window has one, [`TipSlot::page`].
pub struct TipSlot {
    shown: RefCell<Option<CloseTip>>,
    last_warm_close_at: Cell<f64>,
}

impl Default for TipSlot {
    fn default() -> Self {
        Self {
            shown: RefCell::default(),
            last_warm_close_at: Cell::new(f64::NEG_INFINITY),
        }
    }
}

page_wide!(TipSlot);

impl TipSlot {
    /// Whether the next tip opens at once: one is showing, or one closed by leave or blur just now.
    #[must_use]
    pub fn is_warm(&self, now: f64) -> bool {
        self.shown.borrow().is_some() || now - self.last_warm_close_at.get() < TOOLTIP_WARM_MS
    }

    /// Makes `close` the tip on screen, and closes the one that was.
    pub fn claim(&self, close: &CloseTip) {
        let previous = self.shown.borrow().clone();
        if let Some(previous) = previous.filter(|previous| !Rc::ptr_eq(previous, close)) {
            previous();
        }
        *self.shown.borrow_mut() = Some(Rc::clone(close));
    }

    /// Forgets `close` as the tip on screen. `warm` lets the next tip open at once: true for a close by
    /// pointer leave, blur or replacement, false for Escape, a press, a scroll or a resize.
    pub fn release(&self, close: &CloseTip, warm: bool, now: f64) {
        let is_shown = |shown: &CloseTip| Rc::ptr_eq(shown, close);
        if !self.shown.borrow().as_ref().is_some_and(is_shown) {
            return;
        }
        *self.shown.borrow_mut() = None;
        if warm {
            self.last_warm_close_at.set(now);
        }
    }
}
