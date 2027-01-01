//! Where a popover goes. The fake page writes down what it is asked and told.

use std::cell::RefCell;

use kangentic_ui_app::hooks::use_popover_position::{PopoverPage, TriggerEdges, place};
use kangentic_ui_common::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, PopoverStrategy, PopoverVertical, PreferRight,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::check;

#[derive(Deserialize)]
struct Place {
    trigger: [f64; 4],
    popover: (f64, f64),
    window: (f64, f64),
    layout: Option<(f64, f64)>,
    #[serde(skip)]
    log: RefCell<Vec<Value>>,
}

impl PopoverPage for Place {
    fn trigger(&self) -> TriggerEdges {
        let [left, top, width, height] = self.trigger;
        let (right, bottom) = (left + width, top + height);
        TriggerEdges {
            left,
            top,
            right,
            bottom,
            width,
        }
    }
    fn popover_size(&self) -> (f64, f64) {
        self.log.borrow_mut().push(json!("measured"));
        self.popover
    }
    fn window_size(&self) -> (f64, f64) {
        self.window
    }
    fn layout_size(&self) -> (f64, f64) {
        self.layout.unwrap_or(self.window)
    }
    fn write(&self, name: &str, value: &str) {
        self.log.borrow_mut().push(json!([name, value]));
    }
}

fn options(given: &Value) -> PopoverOptions {
    let usual = PopoverOptions::default();
    PopoverOptions {
        mode: if given["mode"] == "flyout" {
            PopoverMode::Flyout
        } else {
            PopoverMode::Dropdown
        },
        viewport_padding: given["viewportPadding"]
            .as_f64()
            .unwrap_or(usual.viewport_padding),
        prefer_right: match given["preferRight"].as_bool() {
            Some(true) => PreferRight::Yes,
            Some(false) => PreferRight::No,
            None => PreferRight::Auto,
        },
        prefer_vertical: if given["preferVertical"] == "above" {
            PopoverVertical::Above
        } else {
            PopoverVertical::Below
        },
        strategy: if given["strategy"] == "fixed" {
            PopoverStrategy::Fixed
        } else {
            PopoverStrategy::Absolute
        },
        match_trigger_width: given["matchTriggerWidth"] == true,
    }
}

fn check_places(fixture: &str) {
    check(fixture, |case| {
        let page: Place = case.argument(1);
        let placement = place(&page, options(&case.argument(0)));
        let vertical = match placement.vertical {
            PopoverVertical::Below => "below",
            PopoverVertical::Above => "above",
        };
        let horizontal = match placement.horizontal {
            PopoverHorizontal::Left => "left",
            PopoverHorizontal::Right => "right",
        };
        json!({
            "log": page.log.take(),
            "placement": { "vertical": vertical, "horizontal": horizontal },
        })
    });
}

#[test]
fn a_popover_goes_where_the_window_has_room() {
    check_places("popover-position");
}

#[test]
fn a_flyout_in_the_window_touches_its_trigger_and_stays_in_view() {
    check_places("newer/fixed-flyout-position");
}
