//! Where a card dragged into another column lands, and what shows it before the drop: the column's cards
//! part under the dragged card, and a dimmed copy of it fills the slot.
//!
//! The parting is a transform on each card at or past the slot. No card changes its column during a drag,
//! and what a drop is measured against leaves transforms out, so the gap does not move the target.

use std::collections::{HashMap, HashSet};

use kangentic_shared_domain::sessions::{
    RunGroup, RunOrderAnchor, ids_with_task_at_anchor, sort_by_run_order,
};
use kangentic_shared_types::{Number, Task};
use serde::Deserialize;

use crate::page::{Page, StyledElement};

/// The space between two cards of a column, in CSS pixels.
pub const CARD_GAP_PX: f64 = 8.0;

const SHIFT_ATTRIBUTE: &str = "data-drop-shift";
const SETTLE_ATTRIBUTE: &str = "data-drop-settle";
const GAP_PROPERTY: &str = "--drop-gap";
/// Shows the slot's card, which is not displayed without it.
const SLOT_VISIBLE_ATTRIBUTE: &str = "data-visible";
const LANE_SLOT_SELECTOR: &str = ":scope > [data-drop-slot]";

/// The cards of a column that a drop from another column is placed among, in the order they show.
/// `group_of` is for a column with an agent limit, which shows its cards in run order.
#[must_use]
pub fn lane_tasks_for_drop<'a>(
    tasks: &'a [Task],
    lane_id: &str,
    active_id: &str,
    group_of: Option<&dyn Fn(&str) -> RunGroup>,
) -> Vec<&'a Task> {
    let in_lane = |task: &&Task| task.swimlane_id == lane_id && task.id != active_id;
    let mut lane_tasks: Vec<&Task> = tasks.iter().filter(in_lane).collect();
    if let Some(group_of) = group_of {
        return sort_by_run_order(lane_tasks, group_of);
    }
    // Adding 0 makes -0 the same as 0, as it is in JavaScript.
    let place = |task: &Task| task.position.get() + 0.0;
    lane_tasks.sort_by(|first, second| place(first).total_cmp(&place(second)));
    lane_tasks
}

/// The top and bottom edge of a card that shows, with no transform.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct CardSpan {
    pub top: f64,
    pub bottom: f64,
}

/// The slot whose place is nearest the dragged card's middle, so the gap opens under the card and moves on
/// halfway between two slots. Slot `k` is before card `k`, and the last one is after the last card. `spans`
/// go from top to bottom.
#[must_use]
pub fn slot_index_at(
    ghost_center_y: f64,
    spans: &[CardSpan],
    incoming_height: f64,
    gap: f64,
) -> usize {
    let Some(last) = spans.last() else { return 0 };
    let tops = spans.iter().map(|span| span.top).chain([last.bottom + gap]);
    let (mut nearest_slot, mut nearest_distance) = (0, f64::INFINITY);
    for (slot, top) in tops.enumerate() {
        let distance = (ghost_center_y - (top + incoming_height / 2.0)).abs();
        if distance < nearest_distance {
            (nearest_slot, nearest_distance) = (slot, distance);
        }
    }
    nearest_slot
}

/// Where something is from top to bottom, in the coordinates the drag is measured in.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct VerticalPlace {
    pub top: f64,
    pub height: f64,
}

/// A place the dragged card is over or near.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DropCollision {
    /// A task's id, or a column's.
    pub id: String,
    /// `None` when it was not measured.
    pub place: Option<VerticalPlace>,
}

/// One moment of a drag.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DropMoment {
    /// Whether the card is over anything.
    pub has_target: bool,
    /// Where the dragged card is now, or `None` before it is measured.
    pub ghost: Option<VerticalPlace>,
    pub collisions: Vec<DropCollision>,
}

/// The place in `lane_tasks` a drop from another column goes to. The preview and the drop both ask this, so
/// the card lands where the gap was.
///
/// The cards' own places decide, not what the card is over: that can be the column itself while the card is
/// on another card. With no card of the column near, the place is the end.
#[must_use]
pub fn get_insertion_index(moment: &DropMoment, lane_tasks: &[&Task]) -> usize {
    if !moment.has_target {
        return 0;
    }
    let Some(ghost) = moment.ghost else {
        return lane_tasks.len();
    };
    let ids = lane_tasks.iter().enumerate();
    let index_by_id: HashMap<&str, usize> =
        ids.map(|(index, task)| (task.id.as_str(), index)).collect();
    let placed = moment.collisions.iter().filter_map(|collision| {
        let index = *index_by_id.get(collision.id.as_str())?;
        let VerticalPlace { top, height } = collision.place?;
        let bottom = top + height;
        Some((index, CardSpan { top, bottom }))
    });
    let mut rendered: Vec<(usize, CardSpan)> = placed.collect();
    // They arrive nearest first.
    rendered.sort_by_key(|(index, _)| *index);
    let Some((last, _)) = rendered.last() else {
        return lane_tasks.len();
    };
    let spans: Vec<CardSpan> = rendered.iter().map(|(_, span)| *span).collect();
    let ghost_center = ghost.top + ghost.height / 2.0;
    let slot = slot_index_at(ghost_center, &spans, ghost.height, CARD_GAP_PX);
    // A filter can hide cards, so this counts them too: before a card that shows, or after the last one.
    rendered.get(slot).map_or(last + 1, |(index, _)| *index)
}

/// The stored position a drop on `slot` asks main for. Positions can have holes, so it is the position of
/// the card that has the slot, and past the last card one more than that card's.
#[must_use]
pub fn raw_drop_position(lane_tasks: &[&Task], slot: usize) -> Number {
    if let Some(task) = lane_tasks.get(slot) {
        return task.position;
    }
    let last = lane_tasks.last();
    last.map_or(Number::ZERO, |last| last.position + Number::new(1.0))
}

/// The place among `position_order`, a column's cards by position, that a card restored from Done takes.
/// In a column with a limit `slot` counts in run order, so there the anchor says where.
#[must_use]
pub fn restore_position(
    position_order: &[&Task],
    task_id: &str,
    slot: usize,
    anchor: Option<&RunOrderAnchor>,
) -> usize {
    let Some(anchor) = anchor else { return slot };
    let ids: Vec<String> = position_order.iter().map(|task| task.id.clone()).collect();
    let placed = ids_with_task_at_anchor(&ids, task_id, anchor);
    placed.iter().position(|id| id == task_id).unwrap_or(slot)
}

/// A drag, as far as it decides which column parts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DropGapInput {
    /// A task's id, or `column:` and a column's.
    pub active_id: String,
    pub origin_lane_id: Option<String>,
    pub target_lane_id: Option<String>,
    pub done_lane_id: Option<String>,
    /// The column a workflow holds the card in.
    pub locked_lane_id: Option<String>,
    /// Whether the workflow would refuse the move.
    pub refused: bool,
}

/// The column whose cards part for this drag. The card's own column parts by itself, and Done has a drop
/// place of its own.
#[must_use]
pub fn drop_gap_target(input: &DropGapInput) -> Option<&str> {
    let given = |id: &Option<String>| id.as_ref().is_some_and(|id| !id.is_empty());
    let target = input.target_lane_id.as_deref()?;
    let is_refused = input.active_id.starts_with("column:")
        || !given(&input.target_lane_id)
        || !given(&input.origin_lane_id)
        || input.origin_lane_id.as_deref() == Some(target)
        || input.done_lane_id.as_deref() == Some(target)
        || given(&input.locked_lane_id)
        || input.refused;
    (!is_refused).then_some(target)
}

/// The element that holds a column's cards.
pub fn lane_task_list<Doc: Page>(page: &Doc, lane_id: &str) -> Option<Doc::Element> {
    let lane_id = page.escape_selector(lane_id);
    page.query(&format!("[data-swimlane-task-list=\"{lane_id}\"]"))
}

/// The cards a column shows, each with its task's id.
fn rendered_cards<Node: StyledElement>(list: &Node) -> impl Iterator<Item = (String, Node)> {
    let cards = list.query_all(":scope > [data-task-id]").into_iter();
    cards.filter_map(|card| Some((card.attribute("data-task-id")?, card)))
}

fn has<Node: StyledElement>(element: &Node, attribute: &str) -> bool {
    element.attribute(attribute).is_some()
}

fn unshift_card(card: &impl StyledElement) {
    card.remove_attribute(SHIFT_ATTRIBUTE);
    card.remove_style(GAP_PROPERTY);
}

/// Parts the cards that show at `slot`: each one at or past it goes down by `gap_px`. The style sheet turns
/// the attribute into the move. A card that is right already is not written to.
pub fn apply_drop_gap(list: &impl StyledElement, lane_tasks: &[&Task], slot: usize, gap_px: f64) {
    let past_slot = lane_tasks.iter().skip(slot);
    let shifted: HashSet<&str> = past_slot.map(|task| task.id.as_str()).collect();
    let gap = format!("{}px", Number::new(gap_px));
    for (task_id, card) in rendered_cards(list) {
        if shifted.contains(task_id.as_str()) {
            if card.style(GAP_PROPERTY) != gap {
                card.set_style(GAP_PROPERTY, &gap);
            }
            if !has(&card, SHIFT_ATTRIBUTE) {
                card.set_attribute(SHIFT_ATTRIBUTE, "");
            }
        } else if has(&card, SHIFT_ATTRIBUTE) {
            unshift_card(&card);
        }
    }
}

/// What a picture of a card does not carry, or a selector or a screen reader would take it for the card.
const LIVE_CARD_ATTRIBUTES: [&str; 10] = [
    "data-task-id",
    "data-testid",
    "id",
    "tabindex",
    "role",
    "aria-roledescription",
    "aria-describedby",
    "aria-description",
    "aria-pressed",
    "aria-disabled",
];

/// A picture of a card to fill the slot with. It is taken from the card under the pointer, which looks the
/// way it will land.
pub fn inert_card_copy<Node: StyledElement>(card: &Node) -> Node {
    let copy = card.deep_copy();
    for element in std::iter::once(copy.clone()).chain(copy.query_all("*")) {
        for attribute in LIVE_CARD_ATTRIBUTES {
            element.remove_attribute(attribute);
        }
    }
    // These belong to the card under the pointer alone.
    copy.remove_class("shadow-xl");
    for property in ["transform", "transition", "opacity"] {
        copy.remove_style(property);
    }
    copy
}

/// Moves the column's slot card to `slot`: before the first card that shows at or past it, else after the
/// last one, else at the top of the column. A slot card that was hidden is filled with a picture of
/// `find_card_template`'s card first.
///
/// It reads the layout before it writes, so call it before [`apply_drop_gap`].
pub fn place_drop_slot<Node: StyledElement>(
    list: &Node,
    lane_tasks: &[&Task],
    slot: usize,
    height_px: f64,
    find_card_template: impl FnOnce() -> Option<Node>,
) {
    let Some(slot_element) = list.query(LANE_SLOT_SELECTOR) else {
        return;
    };
    let card_by_id: HashMap<String, Node> = rendered_cards(list).collect();
    let shown = |task: &&Task| card_by_id.get(&task.id);
    let (before, after) = lane_tasks.split_at(slot.min(lane_tasks.len()));
    let top = if let Some(card) = after.iter().find_map(shown) {
        card.offset_top()
    } else if let Some(card) = before.iter().rev().find_map(shown) {
        card.offset_top() + card.offset_height() + CARD_GAP_PX
    } else {
        list.padding_top()
    };
    if !has(&slot_element, SLOT_VISIBLE_ATTRIBUTE) {
        let copy = find_card_template().map(|card| inert_card_copy(&card));
        slot_element.replace_children(copy.as_slice());
    }
    slot_element.set_style("height", &format!("{}px", Number::new(height_px)));
    let transform = format!("translate3d(0px, {}px, 0)", Number::new(top));
    slot_element.set_style("transform", &transform);
    slot_element.set_attribute(SLOT_VISIBLE_ATTRIBUTE, "");
}

fn hide_drop_slot(slot_element: &impl StyledElement) {
    slot_element.remove_attribute(SLOT_VISIBLE_ATTRIBUTE);
    slot_element.replace_children(&[]);
}

/// Closes a column's gap: its cards go back and its slot card goes away.
pub fn close_drop_gap(list: &impl StyledElement) {
    for (_, card) in rendered_cards(list) {
        unshift_card(&card);
    }
    if let Some(slot_element) = list.query(LANE_SLOT_SELECTOR) {
        hide_drop_slot(&slot_element);
    }
}

/// The dropped card is in the column now. Each shifted card is held where it rests, with no motion, and the
/// slot card goes, so nothing moves on the screen. [`release_drop_settle`] ends the hold once the drag's
/// own motion has run its course.
pub fn settle_drop_gap(page: &impl Page<Element: StyledElement>) {
    for card in page.query_all("[data-drop-shift]") {
        // The hold reads the same property as the shift.
        card.set_style(GAP_PROPERTY, "0px");
        card.remove_attribute(SHIFT_ATTRIBUTE);
        card.set_attribute(SETTLE_ATTRIBUTE, "");
    }
    for slot_element in page.query_all("[data-drop-slot][data-visible]") {
        hide_drop_slot(&slot_element);
    }
}

/// Ends the hold. The cards rest there by themselves by now.
pub fn release_drop_settle(page: &impl Page<Element: StyledElement>) {
    for card in page.query_all("[data-drop-settle]") {
        card.remove_attribute(SETTLE_ATTRIBUTE);
        card.remove_style(GAP_PROPERTY);
    }
}

/// Removes everything a gap left on the page, for a drag that ends any other way.
pub fn clear_drop_gap_dom(page: &impl Page<Element: StyledElement>) {
    for card in page.query_all("[data-drop-shift], [data-drop-settle]") {
        card.remove_attribute(SHIFT_ATTRIBUTE);
        card.remove_attribute(SETTLE_ATTRIBUTE);
        card.remove_style(GAP_PROPERTY);
    }
    for slot_element in page.query_all("[data-drop-slot]") {
        hide_drop_slot(&slot_element);
    }
}
