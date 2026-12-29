//! Picking lines of a diff to comment on: `line-pick.ts`. A click on a line number picks that line, and a drag or a
//! click with Shift picks more. Each side picks its own lines. Where both texts are shown in one, a removed line
//! stands between the lines of the new text with no number of its own, and a click beside it picks it.
//!
//! The viewer selects a line whose number is clicked. That is taken back once the pointer goes up.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_diff_editor::page::{DiffEditor, Side, Spot};
use kangentic_diff_editor::ranges::Position;
use kangentic_ui_common::page::{self, Listener};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, MouseEvent};

use crate::changes_pick_diff::{LinePick, PickLineChange};

/// Removed lines that stand between the lines of the new text.
#[derive(Debug, Clone, PartialEq)]
pub struct DeletedZone {
    /// What is beside the lines.
    pub margin: HtmlElement,
    /// The first line of the old text in it.
    pub first_line: usize,
}

/// A pick while it is made. The line it began on stays.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivePick {
    pub lines: LinePick,
    pub anchor: usize,
    pub zone: Option<DeletedZone>,
}

/// Who hears of the picks.
pub trait LinePickHandlers {
    fn is_enabled(&self) -> bool;
    fn current(&self) -> Option<ActivePick>;
    fn picked(&self, pick: ActivePick);
    /// The pointer went up.
    fn pick_ended(&self);
}

#[derive(Debug, Clone, PartialEq)]
struct Hit {
    side: Side,
    line: usize,
    zone: Option<DeletedZone>,
}

impl Hit {
    fn pick_from(self, anchor: usize) -> ActivePick {
        ActivePick {
            zone: self.zone,
            ..pick_between(anchor, self.side, self.line)
        }
    }
}

/// The lines from where a pick began to where the pointer is.
#[must_use]
pub fn pick_between(anchor: usize, side: Side, line: usize) -> ActivePick {
    ActivePick {
        lines: LinePick {
            side,
            start: anchor.min(line),
            end: anchor.max(line),
        },
        anchor,
        zone: None,
    }
}

/// The line of the new text that the removed lines of a change stand below: `lineChangeZoneAfter`.
#[must_use]
pub fn zone_after(change: &PickLineChange) -> usize {
    if change.modified_end_line_number == 0 {
        change.modified_start_line_number
    } else {
        change.modified_start_line_number.saturating_sub(1)
    }
}

/// The change whose removed lines stand below a line.
///
/// The viewer says 1 for what stands above the first line, as monaco does. So lines removed at the very top belong to
/// no change here, or to the wrong one. The original has the same fault.
#[must_use]
pub fn change_of_zone(changes: &[PickLineChange], after_line: usize) -> Option<&PickLineChange> {
    changes
        .iter()
        .find(|change| change.original_end_line_number > 0 && zone_after(change) == after_line)
}

/// The old line at a height in such a zone, counted from its top.
#[must_use]
pub fn line_in_zone(change: &PickLineChange, down: f64, line_height: f64) -> usize {
    let last = change
        .original_end_line_number
        .saturating_sub(change.original_start_line_number);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "it is a small number and not below zero"
    )]
    let row = (down / line_height).floor().max(0.0) as usize;
    change.original_start_line_number + row.min(last)
}

fn closest<Found: JsCast>(element: &Element, selector: &str) -> Option<Found> {
    // It fails only for a selector that is none.
    element.closest(selector).ok()??.dyn_into().ok()
}

fn hit_deleted(
    viewer: &DiffEditor,
    after_line: usize,
    element: &Element,
    down: f64,
) -> Option<Hit> {
    // The light bulb there opens a menu of its own.
    if closest::<Element>(element, ".lightbulb-glyph").is_some() {
        return None;
    }
    let margin: HtmlElement = closest(element, ".inline-deleted-margin-view-zone")?;
    let changes: Vec<_> = viewer.changes()?.iter().map(PickLineChange::from).collect();
    let change = change_of_zone(&changes, after_line)?;
    let from_top = down - margin.get_bounding_client_rect().top();
    Some(Hit {
        side: Side::Original,
        line: line_in_zone(change, from_top, LINE_HEIGHT),
        zone: Some(DeletedZone {
            margin,
            first_line: change.original_start_line_number,
        }),
    })
}

/// Pixels, as `DiffViewer.tsx` sets it.
pub const LINE_HEIGHT: f64 = 18.0;

/// What of a side is at a place of the page. `element` is what the event is on, and without one it is looked up.
fn hit_at(
    viewer: &DiffEditor,
    side: Side,
    spot: Spot,
    element: Option<Element>,
    (across, down): (f64, f64),
) -> Option<Hit> {
    match spot {
        Spot::Number(line) => Some(Hit {
            side,
            line,
            zone: None,
        }),
        Spot::ZoneMargin(after_line) if side == Side::Modified => {
            #[expect(clippy::cast_possible_truncation, reason = "a page is far smaller")]
            let at_point = || page::document()?.element_from_point(across as f32, down as f32);
            hit_deleted(viewer, after_line, &element.or_else(at_point)?, down)
        }
        Spot::ZoneMargin(_) | Spot::Elsewhere => None,
    }
}

fn place_of(event: &MouseEvent) -> (f64, f64) {
    // `client_x()` cuts the parts of a pixel off.
    let read = |name: &str| js_sys::Reflect::get(event, &name.into()).ok()?.as_f64();
    (
        read("clientX").unwrap_or_else(|| event.client_x().into()),
        read("clientY").unwrap_or_else(|| event.client_y().into()),
    )
}

/// Makes picks of the presses on a viewer.
pub struct LinePicker {
    handlers: Rc<dyn LinePickHandlers>,
    /// What hears the pointer until it goes up.
    gesture: Rc<RefCell<Vec<Listener>>>,
}

impl LinePicker {
    #[must_use]
    pub fn new(handlers: Rc<dyn LinePickHandlers>) -> Self {
        Self {
            handlers,
            gesture: Rc::default(),
        }
    }

    fn end_gesture(gesture: &RefCell<Vec<Listener>>) {
        let ended = gesture.take();
        drop(ended);
    }

    /// Hears of a press on a side of the viewer, after the viewer took it.
    pub fn press(&self, viewer: &Rc<DiffEditor>, side: Side, event: &MouseEvent, spot: Spot) {
        if !self.handlers.is_enabled() || event.button() != 0 {
            return;
        }
        let element = event.target().and_then(|target| target.dyn_into().ok());
        let Some(hit) = hit_at(viewer, side, spot, element, place_of(event)) else {
            return;
        };
        let extended = self
            .handlers
            .current()
            .filter(|current| event.shift_key() && current.lines.side == hit.side);
        let anchor = extended.map_or(hit.line, |current| current.anchor);
        self.handlers.picked(hit.clone().pick_from(anchor));
        Self::end_gesture(&self.gesture);
        let Some(window) = page::window() else {
            return;
        };

        let (handlers, watched) = (Rc::clone(&self.handlers), Rc::downgrade(viewer));
        let moving = Listener::capture(&window, "pointermove", move |event| {
            let (Some(viewer), Ok(event)) = (watched.upgrade(), event.dyn_into::<MouseEvent>())
            else {
                return;
            };
            let place = place_of(&event);
            let spot = viewer.spot_at(side, place.0, place.1);
            // It stays on the side and among the lines it began in.
            if let Some(moved) = hit_at(&viewer, side, spot, None, place)
                && moved.side == hit.side
                && moved.zone.as_ref().map(|zone| &zone.margin)
                    == hit.zone.as_ref().map(|zone| &zone.margin)
            {
                handlers.picked(moved.pick_from(anchor));
            }
        });
        let (handlers, watched) = (Rc::clone(&self.handlers), Rc::downgrade(viewer));
        let gesture = Rc::downgrade(&self.gesture);
        let ending = Listener::capture(&window, "pointerup", move |_| {
            if let Some(gesture) = gesture.upgrade() {
                Self::end_gesture(&gesture);
            }
            if let Some(viewer) = watched.upgrade() {
                let start = Position::new(viewer.cursor(side).line, 1);
                viewer.select(side, start, start);
            }
            handlers.pick_ended();
        });
        self.gesture.replace(vec![moving, ending]);
    }
}

impl Drop for LinePicker {
    fn drop(&mut self) {
        Self::end_gesture(&self.gesture);
    }
}

fn all_in(element: &Element, selector: &str) -> Vec<HtmlElement> {
    let found = page::all_in(element, selector).into_iter();
    found
        .filter_map(|element| element.dyn_into().ok())
        .collect()
}

fn top_of(element: &HtmlElement) -> Option<String> {
    element.style().get_property_value("top").ok()
}

/// The rows of the removed lines that `margin` is beside: `deletedZoneRows`.
#[must_use]
pub fn deleted_zone_rows(margin: &HtmlElement) -> Vec<HtmlElement> {
    let Some(editor) = closest::<Element>(margin, ".monaco-editor") else {
        return Vec::new();
    };
    let top = top_of(margin);
    let Some(content) = all_in(&editor, ".line-delete")
        .into_iter()
        .find(|content| top_of(content) == top)
    else {
        return Vec::new();
    };
    let height = |row: &HtmlElement| {
        let top = top_of(row).unwrap_or_default();
        top.trim_end_matches("px").parse::<f64>().unwrap_or(0.0)
    };
    let mut rows = all_in(&content, ".view-line");
    rows.sort_by(|first, second| height(first).total_cmp(&height(second)));
    rows
}

/// The class of a removed row that is picked: `PICKED_DELETED_ROW_CLASS`.
pub const PICKED_DELETED_ROW_CLASS: &str = "line-pick-deleted";
/// The class of the sign beside it: `PICKED_DELETED_MARGIN_CLASS`.
pub const PICKED_DELETED_MARGIN_CLASS: &str = "line-pick-deleted-margin";

/// Colors the picked rows of removed lines until it is dropped.
pub struct DeletedTint(Vec<HtmlElement>);

impl DeletedTint {
    #[must_use]
    pub fn new(zone: &DeletedZone, lines: LinePick) -> Self {
        let first = lines.start.saturating_sub(zone.first_line);
        let count = lines.end - lines.start + 1;
        let picked = |elements: Vec<HtmlElement>, class: &str| {
            let picked: Vec<_> = elements.into_iter().skip(first).take(count).collect();
            for element in &picked {
                // It fails only for a class with a space in it.
                element.class_list().add_1(class).ok();
            }
            picked
        };
        let mut tinted = picked(deleted_zone_rows(&zone.margin), PICKED_DELETED_ROW_CLASS);
        let signs = all_in(&zone.margin, ".delete-sign");
        tinted.extend(picked(signs, PICKED_DELETED_MARGIN_CLASS));
        Self(tinted)
    }
}

impl Drop for DeletedTint {
    fn drop(&mut self) {
        for element in &self.0 {
            let classes = element.class_list();
            // It fails only for a name with a space in it.
            classes
                .remove_2(PICKED_DELETED_ROW_CLASS, PICKED_DELETED_MARGIN_CLASS)
                .ok();
        }
    }
}
