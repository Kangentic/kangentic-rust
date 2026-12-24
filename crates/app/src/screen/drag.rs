//! How cards move on the board. A short form of `useBoardDragDrop.ts`, which `ui-hooks` ports, and of the gap in
//! `board-drop-preview.ts`. It came from the sample board of `ui-kit`, and `join-board` takes it away.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::spawn_forever;
use dioxus::prelude::ReadableExt;
use kangentic_i18n::msg;
use kangentic_ui_helpers_board::board_drop_preview::{CARD_GAP_PX, CardSpan, slot_index_at};
use kangentic_ui_kit::Core;
use kangentic_ui_kit::drag::collision::{closest_center, pointer_within, rect_intersection};
use kangentic_ui_kit::drag::{Collision, CollisionInput, DragEvent, DropMotion, Rect};
use wasm_bindgen::prelude::*;
use web_sys::{Document, Element, HtmlElement};

use super::store::{Ask, Lane};
use super::{BOARD, tell_failure};

/// The column a target belongs to: its own, or that of the card.
fn lane_of<'lanes>(id: &str, lanes: &'lanes [Lane]) -> Option<&'lanes Lane> {
    lanes.iter().find(|lane| lane.id == id || lane.holds(id))
}

pub fn collision(input: CollisionInput) -> Vec<Collision> {
    let board = BOARD.peek();
    let lanes = board.lanes();
    let done = lanes.iter().find(|lane| lane.is_done).map(|lane| &*lane.id);
    let on_done = pointer_within(&input.only(|id| Some(id) == done));
    if !on_done.is_empty() {
        return on_done;
    }
    let own = lane_of(&input.active, lanes).map(|lane| &*lane.id);
    let hits = rect_intersection(
        &input.only(|id| id.strip_prefix("column:").is_some_and(|lane| Some(lane) != done)),
    );
    let Some(target) = hits.first().and_then(|hit| hit.id.strip_prefix("column:")) else {
        let is_lane = |id: &str| lanes.iter().any(|lane| lane.id == id);
        return closest_center(&input.only(|id| is_lane(id) && Some(id) != own));
    };
    let Some(lane) = lanes.iter().find(|lane| lane.id == target) else {
        return Vec::new();
    };
    let is_own = own == Some(target);
    closest_center(&input.only(|id| (id == target && !is_own) || lane.cards.iter().any(|card| card.id == id)))
}

#[derive(Default)]
pub struct BoardDrag {
    origin: Option<String>,
    lit: Option<String>,
    gap: Option<(String, usize)>,
    over_done: bool,
    /// The cards made room, and wait for the card that was dropped.
    handed_over: bool,
}

impl BoardDrag {
    pub fn motion(&self) -> DropMotion {
        if self.over_done {
            DropMotion::Hide
        } else {
            DropMotion::Slide
        }
    }

    pub fn start(&mut self, event: &DragEvent) {
        clear_gaps();
        let board = BOARD.peek();
        *self = Self {
            origin: lane_of(&event.active.id, board.lanes()).map(|lane| lane.id.clone()),
            ..Self::default()
        };
    }

    pub fn moved(&mut self, event: &DragEvent) {
        let board = BOARD.peek();
        let over = event.over.as_ref();
        let lane = over
            .and_then(|over| lane_of(&over.id, board.lanes()))
            .filter(|lane| !lane.is_done && self.origin.as_ref().is_some_and(|origin| *origin != lane.id));
        let Some(lane) = lane else {
            if let Some((previous, _)) = self.gap.take() {
                close_gap(&previous);
            }
            return;
        };
        let slot = slot_of(event, lane);
        let is_same = |(id, at): &(String, usize)| *id == lane.id && *at == slot;
        if self.gap.as_ref().is_some_and(is_same) {
            return;
        }
        if let Some((previous, _)) = self.gap.take_if(|(id, _)| *id != lane.id) {
            close_gap(&previous);
        }
        open_gap(lane, slot, event.active.now.height);
        self.gap = Some((lane.id.clone(), slot));
    }

    pub fn over(&mut self, event: &DragEvent) {
        self.moved(event);
        let board = BOARD.peek();
        let over = event.over.as_ref();
        let target = over.and_then(|over| lane_of(&over.id, board.lanes()));
        self.over_done = target.is_some_and(|lane| lane.is_done);
        self.light(target.filter(|lane| !lane.is_done).map(|lane| lane.id.clone()));
    }

    fn light(&mut self, lane: Option<String>) {
        if self.lit == lane {
            return;
        }
        let find = |id: &String| find(&format!("[data-swimlane-id=\"{id}\"]"));
        if let Some(previous) = self.lit.as_ref().and_then(find) {
            let _ = previous.class_list().remove_1("drop-highlight");
        }
        if let Some(next) = lane.as_ref().and_then(find) {
            let _ = next.class_list().add_1("drop-highlight");
        }
        self.lit = lane;
    }

    pub fn cancel(&mut self) {
        self.light(None);
        self.gap = None;
        clear_gaps();
    }

    pub fn end(this: &Rc<RefCell<Self>>, event: &DragEvent, core: &Core) {
        let target = this.borrow_mut().target_of(event);
        let asked = target.and_then(|(lane, slot)| BOARD.write().drop_on(&event.active.id, &lane, slot));
        let Some((number, ask)) = asked else {
            // No card is drawn in a new place, so nothing else closes the gap.
            this.borrow_mut().handed_over = false;
            clear_gaps();
            return;
        };
        let core = core.clone();
        // No component owns it, so it goes on when the board is gone.
        spawn_forever(async move {
            let is_restore = matches!(ask, Ask::Unarchive(_));
            let (title, answer) = match ask {
                Ask::Move(ask) => (msg!("Couldn't move task"), core.request(&ask).await),
                Ask::Reorder(ask) => (msg!("Couldn't reorder task"), core.request(&ask).await),
                Ask::Unarchive(ask) => {
                    let answer = core.request(&ask).await.map(|_| ());
                    (msg!("Couldn't restore task"), answer)
                }
            };
            let is_replaced = BOARD.write().answered(number, &answer);
            if let Err(failure) = answer
                && (is_restore || !is_replaced)
            {
                tell_failure(title, &failure);
            }
        });
    }

    /// The column and the slot the card was dropped on.
    fn target_of(&mut self, event: &DragEvent) -> Option<(String, usize)> {
        self.light(None);
        self.handed_over = self.gap.take().is_some();
        let active = &*event.active.id;
        let over = event.over.as_ref().filter(|over| *over.id != *active)?;
        let board = BOARD.peek();
        let from = lane_of(active, board.lanes())?;
        let to = lane_of(&over.id, board.lanes())?;
        let slot = if from.id == to.id {
            // Only on another card. The empty part of its own column changes nothing.
            to.cards.iter().position(|card| *card.id == *over.id)?
        } else {
            slot_of(event, to)
        };
        Some((to.id.clone(), slot))
    }

    /// After the dropped card is drawn in its column.
    pub fn settle(this: &Rc<RefCell<Self>>) {
        if !std::mem::take(&mut this.borrow_mut().handed_over) {
            return;
        }
        for card in every("[data-drop-shift]") {
            let _ = card.style().set_property("--drop-gap", "0px");
            let _ = card.remove_attribute("data-drop-shift");
            let _ = card.set_attribute("data-drop-settle", "");
        }
        every("[data-drop-slot][data-visible]").iter().for_each(hide_slot);
        after(50, || next_frame(|| next_frame(release)));
    }
}

fn release() {
    for card in every("[data-drop-settle]") {
        let _ = card.remove_attribute("data-drop-settle");
        let _ = card.style().remove_property("--drop-gap");
    }
}

/// Where the card would go in another column.
fn slot_of(event: &DragEvent, lane: &Lane) -> usize {
    let mut shown: Vec<(usize, Rect)> = event
        .collisions
        .iter()
        .filter_map(|collision| {
            let index = lane.cards.iter().position(|card| *card.id == *collision.id)?;
            Some((index, collision.rect))
        })
        .collect();
    shown.sort_by_key(|(index, _)| *index);
    let Some((last, _)) = shown.last() else {
        return lane.cards.len();
    };
    let span = |(_, rect): &(usize, Rect)| CardSpan {
        top: rect.top,
        bottom: rect.bottom(),
    };
    let spans: Vec<CardSpan> = shown.iter().map(span).collect();
    let held = event.active.now;
    let slot = slot_index_at(held.center().y, &spans, held.height, CARD_GAP_PX);
    shown.get(slot).map_or(last + 1, |(index, _)| *index)
}

pub fn document() -> Option<Document> {
    web_sys::window()?.document()
}

fn find(selector: &str) -> Option<HtmlElement> {
    document()?.query_selector(selector).ok()??.dyn_into().ok()
}

fn every(selector: &str) -> Vec<HtmlElement> {
    let found = document().and_then(|document| document.query_selector_all(selector).ok());
    let Some(found) = found else {
        return Vec::new();
    };
    (0..found.length())
        .filter_map(|index| found.get(index)?.dyn_into().ok())
        .collect()
}

fn list_of(lane: &str) -> Option<HtmlElement> {
    find(&format!("[data-swimlane-task-list=\"{lane}\"]"))
}

/// The cards of a list, and the slot that is shown between them.
fn cards_of(list: &HtmlElement) -> (Vec<(String, HtmlElement)>, Option<HtmlElement>) {
    let children = list.children();
    let mut slot = None;
    let mut cards = Vec::new();
    for child in
        (0..children.length()).filter_map(|index| children.item(index)?.dyn_into::<HtmlElement>().ok())
    {
        if let Some(id) = child.get_attribute("data-task-id") {
            cards.push((id, child));
        } else if child.has_attribute("data-drop-slot") {
            slot = Some(child);
        }
    }
    (cards, slot)
}

fn open_gap(lane: &Lane, slot: usize, height: f64) {
    let Some(list) = list_of(&lane.id) else {
        return;
    };
    let (cards, slot_element) = cards_of(&list);
    let of = |index: usize| {
        let id = &lane.cards.get(index)?.id;
        let found = cards.iter().find(|(card, _)| card == id);
        found.map(|(_, element)| element)
    };
    let top = match (of(slot), slot.checked_sub(1).and_then(of)) {
        (Some(next), _) => f64::from(next.offset_top()),
        (None, Some(last)) => f64::from(last.offset_top() + last.offset_height()) + CARD_GAP_PX,
        (None, None) => CARD_GAP_PX,
    };
    if let Some(element) = slot_element {
        if !element.has_attribute("data-visible") {
            let copy = find(".drag-overlay [data-task-id]").and_then(|card| still_copy(&card));
            element.set_text_content(None);
            if let Some(copy) = copy {
                let _ = element.append_child(&copy);
            }
        }
        let _ = element.style().set_property("height", &format!("{height}px"));
        let _ = element
            .style()
            .set_property("transform", &format!("translate3d(0px, {top}px, 0)"));
        let _ = element.set_attribute("data-visible", "");
    }
    let gap = format!("{}px", height + CARD_GAP_PX);
    for (id, element) in &cards {
        let shifted = lane.cards.iter().skip(slot).any(|card| card.id == *id);
        if shifted {
            let _ = element.style().set_property("--drop-gap", &gap);
            let _ = element.set_attribute("data-drop-shift", "");
        } else if element.has_attribute("data-drop-shift") {
            unshift(element);
        }
    }
}

/// A copy of a card that nothing finds as a card.
fn still_copy(card: &Element) -> Option<HtmlElement> {
    let copy: HtmlElement = card.clone_node_with_deep(true).ok()?.dyn_into().ok()?;
    for name in [
        "data-task-id",
        "tabindex",
        "role",
        "aria-roledescription",
        "aria-describedby",
        "aria-disabled",
    ] {
        let _ = copy.remove_attribute(name);
    }
    let _ = copy.class_list().remove_1("shadow-xl");
    for name in ["transform", "transition", "opacity"] {
        let _ = copy.style().remove_property(name);
    }
    Some(copy)
}

fn unshift(card: &HtmlElement) {
    let _ = card.remove_attribute("data-drop-shift");
    let _ = card.style().remove_property("--drop-gap");
}

fn hide_slot(slot: &HtmlElement) {
    let _ = slot.remove_attribute("data-visible");
    slot.set_text_content(None);
}

fn close_gap(lane: &str) {
    if let Some(list) = list_of(lane) {
        let (cards, slot) = cards_of(&list);
        cards.iter().for_each(|(_, card)| unshift(card));
        slot.iter().for_each(hide_slot);
    }
}

fn clear_gaps() {
    every("[data-drop-shift]").iter().for_each(unshift);
    release();
    every("[data-drop-slot]").iter().for_each(hide_slot);
}

pub fn after(milliseconds: i32, call: impl FnOnce() + 'static) {
    if let Some(window) = web_sys::window() {
        let call = Closure::once_into_js(call);
        let _ =
            window.set_timeout_with_callback_and_timeout_and_arguments_0(call.unchecked_ref(), milliseconds);
    }
}

fn next_frame(call: impl FnOnce() + 'static) {
    if let Some(window) = web_sys::window() {
        let call = Closure::once_into_js(call);
        let _ = window.request_animation_frame(call.unchecked_ref());
    }
}
