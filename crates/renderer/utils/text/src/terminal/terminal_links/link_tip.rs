//! The tip a terminal link shows under the pointer: what each click does with it, and the address when the
//! link's text is something else.
//!
//! A terminal link has no element of its own, so the tooltip component cannot place a tip on it. This decides
//! when the tip shows and what it holds, with the component's own classes, dwell and one-tip slot, and a
//! [`LinkTipView`] draws it.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use kangentic_i18n::t;
use kangentic_ui_utils_board::input::keybindings::format_combo_segments;
use serde::{Deserialize, Serialize};

use super::buffer_line_text::CellRange;
use crate::js::trim;
use crate::links::link_open::{LinkAction, LinkTarget, MODIFIED_CLICK_COMBO};
use crate::look::tooltip::{
    CloseTip, LABEL_TIP_CLASS, STACK_TIP_CLASS, TIP_BASE_CLASS, TOOLTIP_DWELL_MS, TipAnchor,
    TipSlot,
};
use crate::page::{TimerId, Timers};

/// A URL opens in a browser. A printed path shows in the file manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalLinkKind {
    Url,
    Path,
}

/// The pointer on a link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkHover {
    pub client_y: f64,
    pub range: CellRange,
    pub kind: TerminalLinkKind,
    /// The address an agent gave the link (OSC 8), which its cells may not read as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osc8_uri: Option<String>,
}

impl LinkHover {
    /// The address counts too: an agent can draw another link over the same cells.
    fn is_same_link(&self, other: &Self) -> bool {
        (self.kind, &self.osc8_uri, self.range) == (other.kind, &other.osc8_uri, other.range)
    }
}

/// One row of the tip: what the click does, and its key chips.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkTipRow {
    pub label: String,
    pub keys: Vec<String>,
    /// The browser the row opens, for a URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<LinkTarget>,
}

/// Everything the tip says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkTipContent {
    /// The address the link opens, when its text does not already say it.
    pub destination: Option<String>,
    pub rows: Vec<LinkTipRow>,
}

/// Where the terminal's cells are in the window, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CellGrid {
    pub left: f64,
    pub top: f64,
    pub cell_width: f64,
    pub cell_height: f64,
    pub rows: u32,
    pub cols: u32,
    /// The buffer row at the top of the view, from 0.
    pub viewport_y: u32,
}

impl CellGrid {
    /// From the box of the terminal's screen, which is exactly `cols` by `rows` cells. `None` for a terminal
    /// with no cells.
    #[must_use]
    pub fn of_screen(
        (left, top): (f64, f64),
        (width, height): (f64, f64),
        (cols, rows): (u32, u32),
        viewport_y: u32,
    ) -> Option<Self> {
        (cols > 0 && rows > 0).then(|| Self {
            left,
            top,
            cell_width: width / f64::from(cols),
            cell_height: height / f64::from(rows),
            rows,
            cols,
            viewport_y,
        })
    }
}

/// The cells the link covers on the row under the pointer, since a tip over the first row of a wrapped link
/// could be far from the pointer. `None` when that row is out of view.
#[must_use]
pub fn link_row_anchor(
    range: &CellRange,
    grid: &CellGrid,
    pointer_client_y: f64,
) -> Option<TipAnchor> {
    if grid.cell_width <= 0.0 || grid.cell_height <= 0.0 {
        return None;
    }
    let pointer_viewport_row = ((pointer_client_y - grid.top) / grid.cell_height).floor();
    // The rows of a range count from 1.
    let pointer_buffer_row = f64::from(grid.viewport_y) + pointer_viewport_row + 1.0;
    let nearest = pointer_buffer_row
        .max(f64::from(range.start.y))
        .min(f64::from(range.end.y));
    let buffer_row = (range.start.y..=range.end.y).find(|row| f64::from(*row) >= nearest)?;
    let viewport_row = buffer_row.checked_sub(1)?.checked_sub(grid.viewport_y)?;
    if viewport_row >= grid.rows {
        return None;
    }
    let (first_column, last_column) = range.columns_on(buffer_row, grid.cols);
    let top = grid.top + f64::from(viewport_row) * grid.cell_height;
    Some(TipAnchor {
        left: grid.left + (f64::from(first_column) - 1.0) * grid.cell_width,
        width: (f64::from(last_column) - f64::from(first_column) + 1.0) * grid.cell_width,
        top,
        bottom: top + grid.cell_height,
    })
}

/// The address a tip shows above its actions, or `None` when the cells already read as it, a slash at the
/// end aside.
#[must_use]
pub fn osc8_destination<'uri>(uri: &'uri str, cell_text: &str) -> Option<&'uri str> {
    let without_slash = |text: &'_ str| text.strip_suffix('/').unwrap_or(text).to_owned();
    (without_slash(trim(cell_text)) != without_slash(uri)).then_some(uri)
}

/// The tip's words, or `None` when there is nothing to say. A path shows in its folder, and a URL lists its
/// actions.
#[must_use]
pub fn link_tip_content(
    kind: TerminalLinkKind,
    actions: &[LinkAction],
    destination: Option<&str>,
    is_mac: bool,
) -> Option<LinkTipContent> {
    let rows = match kind {
        TerminalLinkKind::Path => vec![LinkTipRow {
            label: t!("Show in folder"),
            keys: format_combo_segments(MODIFIED_CLICK_COMBO, is_mac),
            target: None,
        }],
        TerminalLinkKind::Url => {
            let row = |action: &LinkAction| LinkTipRow {
                label: action.target.label().show(),
                keys: format_combo_segments(action.combo, is_mac),
                target: Some(action.target),
            };
            actions.iter().map(row).collect()
        }
    };
    if rows.is_empty() {
        return None;
    }
    let destination = destination.filter(|_| kind == TerminalLinkKind::Url);
    Some(LinkTipContent {
        destination: destination.map(str::to_owned),
        rows,
    })
}

/// How a tip is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkTipShape {
    /// One action, as the tip of any control. Classes: `LABEL_TIP_ROW_CLASS` around `LABEL_TIP_TEXT_CLASS`
    /// and `TIP_KEYS_CLASS`.
    Label,
    /// The address and a rule, when there is one, then a grid with a row for each action. Classes:
    /// `STACK_TIP_HEAD_CLASS`, `STACK_TIP_RULE_CLASS`, `STACK_TIP_ROWS_CLASS`, `STACK_TIP_ROW_KEYS_CLASS`.
    Stack,
}

/// A tip to draw. `place_tip` places it, once its size is known.
#[derive(Debug, Clone, PartialEq)]
pub struct ShownLinkTip {
    pub content: LinkTipContent,
    pub shape: LinkTipShape,
    /// The classes of the tip itself. A tip that opens after its dwell fades in.
    pub class_name: String,
    pub anchor: TipAnchor,
}

impl ShownLinkTip {
    fn new(content: LinkTipContent, anchor: TipAnchor, is_cold: bool) -> Self {
        let (shape, shape_class) = if content.destination.is_none() && content.rows.len() == 1 {
            (LinkTipShape::Label, LABEL_TIP_CLASS)
        } else {
            (LinkTipShape::Stack, STACK_TIP_CLASS)
        };
        let entrance = if is_cold { " overlay-popover-in" } else { "" };
        Self {
            content,
            shape,
            class_name: format!("{TIP_BASE_CLASS} {shape_class}{entrance}"),
            anchor,
        }
    }
}

/// Draws the tip, and says where the terminal is.
///
/// It calls [`TerminalLinkTip::close_cold`] for a press or the wheel on the terminal at any time, and
/// [`TerminalLinkTip::close_shown`] for what closes a tip on screen: Escape (outside text composition), a
/// scroll of something around the terminal, a resize and a blur of the window. It never stops Escape, which is
/// the agent's interrupt.
pub trait LinkTipView {
    /// Where the cells are, or `None` when the terminal is not in the page or has no screen yet.
    fn grid(&self) -> Option<CellGrid>;
    fn draw(&self, tip: ShownLinkTip);
    /// Takes the tip off the page.
    fn remove(&self);
}

/// What a terminal's link gesture tells the tip.
pub trait LinkTip {
    /// The pointer is on a link: the tip opens after the dwell, or at once while tips are warm.
    fn show(&self, hover: LinkHover);
    /// The pointer left the link. The tip closes on the next turn, unless the same link comes straight back.
    fn leave(&self);
}

/// Says what the tip of a link holds, read when it is drawn.
pub type DescribeLink = Box<dyn Fn(&LinkHover) -> Option<LinkTipContent>>;

/// The tip of one terminal.
///
/// The pointer's time on one link is a visit. A busy agent repaints its screen many times a second, and each
/// repaint makes the terminal leave the link and hover it again. So a leave ends the visit only on the next
/// turn, and the same link before then carries on with its dwell and its tip. A close by a press, the wheel or
/// Escape keeps the tip shut for the rest of the visit.
pub struct TerminalLinkTip {
    view: Rc<dyn LinkTipView>,
    describe: DescribeLink,
    timers: Rc<dyn Timers>,
    slot: Rc<TipSlot>,
    /// Closes this tip when another takes the slot.
    close_as_replaced: CloseTip,
    this: Weak<Self>,
    visit: RefCell<Option<LinkHover>>,
    is_visit_closed: Cell<bool>,
    leave_timer: Cell<Option<TimerId>>,
    dwell_timer: Cell<Option<TimerId>>,
    is_drawn: Cell<bool>,
    is_disposed: Cell<bool>,
}

impl TerminalLinkTip {
    /// `slot` is the one that the tooltips of the window have too.
    pub fn new(
        view: Rc<dyn LinkTipView>,
        timers: Rc<dyn Timers>,
        slot: Rc<TipSlot>,
        describe: DescribeLink,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this: &Weak<Self>| {
            let replaced = this.clone();
            let close_as_replaced = move || {
                if let Some(tip) = replaced.upgrade() {
                    // A warm close, and this tip stays shut until the pointer leaves.
                    tip.close(true);
                }
            };
            Self {
                view,
                describe,
                timers,
                slot,
                close_as_replaced: Rc::new(close_as_replaced),
                this: this.clone(),
                visit: RefCell::default(),
                is_visit_closed: Cell::default(),
                leave_timer: Cell::default(),
                dwell_timer: Cell::default(),
                is_drawn: Cell::default(),
                is_disposed: Cell::default(),
            }
        })
    }

    /// Shuts the tip for the rest of this visit, dwell included.
    pub fn close_cold(&self) {
        self.close(false);
    }

    /// The same, when the tip is on screen. A dwell goes on.
    pub fn close_shown(&self) {
        if self.is_drawn.get() {
            self.close(false);
        }
    }

    /// The terminal is gone. Closes the tip and ignores every later hover.
    pub fn dispose(&self) {
        self.is_disposed.set(true);
        self.end_visit(false);
    }

    fn close(&self, warm: bool) {
        self.clear(&self.dwell_timer);
        if self.visit.borrow().is_some() {
            self.is_visit_closed.set(true);
        }
        self.remove_tip(warm);
    }

    fn clear(&self, timer: &Cell<Option<TimerId>>) {
        if let Some(timer) = timer.take() {
            self.timers.clear_timeout(timer);
        }
    }

    fn remove_tip(&self, warm: bool) {
        if self.is_drawn.replace(false) {
            self.view.remove();
            self.slot
                .release(&self.close_as_replaced, warm, self.timers.now());
        }
    }

    fn end_visit(&self, warm: bool) {
        self.clear(&self.dwell_timer);
        self.clear(&self.leave_timer);
        *self.visit.borrow_mut() = None;
        self.is_visit_closed.set(false);
        self.remove_tip(warm);
    }

    fn render(&self, hover: &LinkHover, is_cold: bool) {
        if self.is_disposed.get() || self.is_visit_closed.get() {
            return;
        }
        let grid = self.view.grid();
        let anchor = grid.and_then(|grid| link_row_anchor(&hover.range, &grid, hover.client_y));
        let Some(anchor) = anchor else {
            return;
        };
        let content = (self.describe)(hover).filter(|content| !content.rows.is_empty());
        let Some(content) = content else {
            return;
        };
        self.slot.claim(&self.close_as_replaced);
        self.view.draw(ShownLinkTip::new(content, anchor, is_cold));
        self.is_drawn.set(true);
    }

    /// Runs `run` later, if the tip is still there.
    fn later(&self, delay_ms: f64, run: impl FnOnce(&Self) + 'static) -> TimerId {
        let this = self.this.clone();
        let run = move || {
            if let Some(tip) = this.upgrade() {
                run(&tip);
            }
        };
        self.timers.set_timeout(delay_ms, Box::new(run))
    }
}

impl LinkTip for TerminalLinkTip {
    fn show(&self, hover: LinkHover) {
        if self.is_disposed.get() {
            return;
        }
        let is_same = self
            .visit
            .borrow()
            .as_ref()
            .is_some_and(|visit| visit.is_same_link(&hover));
        if is_same {
            self.clear(&self.leave_timer);
            return;
        }
        // Another link ends the last visit at once, so its tip opens warm.
        self.end_visit(true);
        *self.visit.borrow_mut() = Some(hover.clone());
        if self.slot.is_warm(self.timers.now()) {
            self.render(&hover, false);
            return;
        }
        let dwell = self.later(TOOLTIP_DWELL_MS, move |tip| {
            tip.dwell_timer.set(None);
            tip.render(&hover, true);
        });
        self.dwell_timer.set(Some(dwell));
    }

    fn leave(&self) {
        if self.visit.borrow().is_none() || self.leave_timer.get().is_some() {
            return;
        }
        let leave = self.later(0.0, |tip| {
            tip.leave_timer.set(None);
            tip.end_visit(true);
        });
        self.leave_timer.set(Some(leave));
    }
}
