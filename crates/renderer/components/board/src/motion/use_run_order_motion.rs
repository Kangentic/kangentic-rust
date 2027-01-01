//! Slides the cards of a column with an agent limit to their new places when its order changes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::motion::run_order_slide::slide_offsets;
use dioxus::prelude::*;
use kangentic_ui_common::page;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::board::board_drop_preview::CARD_GAP_PX;
use serde_json::json;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use crate::lanes::lane_widths::{LANE_WIDTH_MOTION_EASING, LANE_WIDTH_MOTION_MS};
use crate::motion::{ARRIVAL_QUIET_MS, Animation, animate, motion_reduced};

/// How far a card in the middle of a slide is drawn from its place.
fn current_offset(card: &WebElement) -> f64 {
    let style = page::window().and_then(|window| window.get_computed_style(card).ok().flatten());
    let transform = style.and_then(|style| style.get_property_value("transform").ok());
    let Some(transform) = transform else {
        return 0.0;
    };
    let number = |numbers: &str, index: usize| -> Option<f64> {
        let number = numbers.trim_end_matches(')').split(',').nth(index)?;
        number.trim().parse().ok()
    };
    let offset = match transform.strip_prefix("matrix3d(") {
        Some(numbers) => number(numbers, 13),
        None => transform
            .strip_prefix("matrix(")
            .and_then(|numbers| number(numbers, 5)),
    };
    offset.unwrap_or_default()
}

/// What the motion compares: the cards of each limited column in their order.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOrders {
    pub orders: Vec<(String, Vec<String>)>,
    /// Another one is an arrival.
    pub project_id: Option<String>,
    pub dragging: bool,
}

#[derive(Default)]
struct Motion {
    previous: RefCell<Option<RunOrders>>,
    quiet_until: Cell<f64>,
    running: RefCell<Vec<(WebElement, Animation)>>,
}

impl Motion {
    fn stop(&self) {
        for (_, animation) in self.running.take() {
            animation.cancel();
        }
    }

    fn change(&self, now: &RunOrders) {
        let previous = self.previous.replace(Some(now.clone()));
        let previous = previous.filter(|previous| previous.project_id == now.project_id);
        if previous.is_none() {
            self.quiet_until.set(page::now() + ARRIVAL_QUIET_MS);
        }
        let is_still = now.dragging || motion_reduced() || page::now() < self.quiet_until.get();
        let Some(previous) = previous.filter(|previous| !previous.dragging && !is_still) else {
            self.stop();
            return;
        };
        self.running
            .borrow_mut()
            .retain(|(_, animation)| !animation.is_over());
        for (lane_id, order) in &now.orders {
            let before = previous.orders.iter().find(|(id, _)| id == lane_id);
            if let Some((_, before)) = before.filter(|(_, before)| before != order) {
                self.slide(lane_id, before, order);
            }
        }
    }

    fn slide(&self, lane_id: &str, before: &[String], order: &[String]) {
        let Some(document) = page::document() else {
            return;
        };
        let lists = document
            .document_element()
            .map(|root| page::all_in(&root, "[data-swimlane-task-list]"));
        let mut lists = lists.unwrap_or_default().into_iter();
        let is_lane = |list: &WebElement| {
            list.get_attribute("data-swimlane-task-list").as_deref() == Some(lane_id)
        };
        let Some(list) = lists.find(is_lane) else {
            return;
        };
        let cards: HashMap<String, WebElement> = page::all_in(&list, ":scope > [data-task-id]")
            .into_iter()
            .filter_map(|card| Some((card.get_attribute("data-task-id")?, card)))
            .collect();
        let height_of = |task_id: &str| {
            let card = cards.get(task_id)?.dyn_ref::<HtmlElement>()?;
            Some(f64::from(card.offset_height()))
        };
        for (task_id, offset) in slide_offsets(before, order, height_of, CARD_GAP_PX) {
            if let Some(card) = cards.get(&task_id) {
                self.slide_card(card, offset);
            }
        }
    }

    /// A change that lands in the middle of a slide starts the card from where it is.
    fn slide_card(&self, card: &WebElement, offset: f64) {
        let mut running = self.running.borrow_mut();
        let sliding = running.iter().position(|(element, _)| element == card);
        let sliding = sliding.map(|index| running.remove(index).1);
        let from = offset + sliding.as_ref().map_or(0.0, |_| current_offset(card));
        if let Some(sliding) = sliding {
            sliding.cancel();
        }
        let keyframes = json!([
            { "transform": format!("translate3d(0, {from}px, 0)") },
            { "transform": "translate3d(0, 0, 0)" },
        ]);
        let animation = animate(
            card,
            &keyframes,
            LANE_WIDTH_MOTION_MS,
            LANE_WIDTH_MOTION_EASING,
        );
        running.extend(animation.map(|animation| (card.clone(), animation)));
    }
}

/// `useRunOrderMotion`. Nothing slides at first, for a moment after another project opens, during a drag, on the
/// drop that ends one, or with animations off.
pub fn use_run_order_motion(orders: RunOrders) {
    let motion = use_hook(|| Rc::new(Motion::default()));
    use_drop({
        let motion = Rc::clone(&motion);
        move || motion.stop()
    });
    use_effect_on(orders, move |orders| motion.change(orders));
}
