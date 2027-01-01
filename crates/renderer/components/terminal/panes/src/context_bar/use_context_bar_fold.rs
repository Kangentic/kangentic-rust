//! Measures the bar whenever it, a pill or what is in it changes, and says which pills fold.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef, SizeWatch, all_in};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::{CssStyleDeclaration, Element as WebElement, MutationObserver, MutationObserverInit};

use crate::context_bar::context_bar_fold::{
    ContextBarFoldId, ContextBarFoldInput, ContextBarFoldItem, METER_COMFORT_TRACK_PX,
    resolve_context_bar_fold,
};

fn style_of(element: &WebElement) -> Option<CssStyleDeclaration> {
    page::window()?.get_computed_style(element).ok()?
}

/// `parseFloat` of a length, and 0 for `normal` or `auto`.
fn pixels(style: Option<&CssStyleDeclaration>, name: &str) -> f64 {
    let value = style.and_then(|style| style.get_property_value(name).ok());
    let value = value.as_deref().and_then(|value| value.strip_suffix("px"));
    value
        .and_then(|value| value.parse().ok())
        .unwrap_or_default()
}

fn width_of(element: &WebElement) -> f64 {
    element.get_bounding_client_rect().width()
}

fn min_width_of(track: &WebElement) -> f64 {
    pixels(style_of(track).as_ref(), "min-width")
}

/// How narrow a meter can get: its width without what its tracks have above their least.
fn meter_minimum_width(meter: &WebElement, width: f64) -> f64 {
    let tracks = all_in(meter, "[data-meter-track]");
    tracks.iter().fold(width, |minimum, track| {
        minimum - (width_of(track) - min_width_of(track))
    })
}

fn meter_comfort_width(meter: &WebElement) -> f64 {
    let tracks = all_in(meter, "[data-meter-track]");
    tracks.iter().fold(0.0, |comfort, track| {
        comfort + (METER_COMFORT_TRACK_PX - min_width_of(track)).max(0.0)
    })
}

/// The width of a pill's part that folds by itself, with the gap or the margin before it.
fn inner_part_width(part: &WebElement) -> f64 {
    let parent_gap = part.parent_element().map_or(0.0, |parent| {
        pixels(style_of(&parent).as_ref(), "column-gap")
    });
    width_of(part) + pixels(style_of(part).as_ref(), "margin-left") + parent_gap
}

fn fold_id_of(element: &WebElement) -> Option<ContextBarFoldId> {
    ContextBarFoldId::from_name(&element.get_attribute("data-fold-id")?)
}

#[must_use]
fn measure_context_bar_fold(bar: &WebElement) -> ContextBarFoldInput {
    let style = style_of(bar);
    let style = style.as_ref();
    let gap = pixels(style, "column-gap");
    let mut measured = ContextBarFoldInput {
        available: f64::from(bar.client_width())
            - pixels(style, "padding-left")
            - pixels(style, "padding-right"),
        fixed_width: -gap,
        items: Vec::new(),
        more_width: 0.0,
        meter_comfort: BTreeMap::new(),
    };
    let children = bar.children();
    for child in (0..children.length()).filter_map(|index| children.item(index)) {
        let display = style_of(&child).and_then(|style| style.get_property_value("display").ok());
        if display.as_deref() == Some("none") {
            continue;
        }
        if child.has_attribute("data-fold-more") {
            measured.more_width = width_of(&child) + gap;
            continue;
        }
        let mut width = width_of(&child);
        for part in all_in(&child, "[data-fold-id]") {
            let Some(id) = fold_id_of(&part) else {
                continue;
            };
            let part_width = inner_part_width(&part);
            if !part.has_attribute("data-folded") {
                width -= part_width;
            }
            measured.items.push(ContextBarFoldItem {
                id,
                width: part_width,
            });
        }
        let is_meter = child.has_attribute("data-meter");
        if is_meter {
            width = meter_minimum_width(&child, width);
        }
        if let Some(id) = fold_id_of(&child) {
            measured.items.push(ContextBarFoldItem {
                id,
                width: width + gap,
            });
            if is_meter {
                measured
                    .meter_comfort
                    .insert(id, meter_comfort_width(&child));
            }
        } else {
            measured.fixed_width += width + gap;
        }
    }
    measured
}

/// The pills that fold. They stay as they are while `frozen`, so that nothing moves under an open list.
#[must_use]
pub fn use_context_bar_fold(
    bar: &ElementRef,
    active: bool,
    frozen: bool,
) -> BTreeSet<ContextBarFoldId> {
    let mut folded = use_signal(BTreeSet::new);
    let bar = bar.clone();
    use_effect_on((active, frozen), move |&(active, frozen)| {
        let bar = bar.get().filter(|_| active && !frozen)?;
        let recompute = {
            let bar = bar.clone();
            move || {
                let next = resolve_context_bar_fold(&measure_context_bar_fold(&bar));
                if *folded.peek() != next {
                    folded.set(next);
                }
            }
        };
        // It calls back once for each element it starts to watch.
        let watch_row = {
            let (bar, recompute) = (bar.clone(), recompute.clone());
            move || {
                let sizes = SizeWatch::new(recompute.clone())?;
                sizes.watch(&bar);
                for element in all_in(&bar, ":scope > *, [data-fold-id]") {
                    sizes.watch(&element);
                }
                Some(sizes)
            }
        };
        let sizes = Rc::new(RefCell::new(watch_row()));
        let changed = {
            let (sizes, mut recompute) = (Rc::clone(&sizes), recompute.clone());
            let mut changed = page::here(move |()| {
                sizes.replace(watch_row());
                recompute();
            });
            Closure::<dyn FnMut()>::new(move || changed(()))
        };
        let observer = MutationObserver::new(changed.as_ref().unchecked_ref()).ok()?;
        let what = MutationObserverInit::new();
        what.set_child_list(true);
        what.set_subtree(true);
        // Fails only when it is told to watch nothing.
        let _ = observer.observe_with_options(&bar, &what);
        let mut first = recompute;
        first();
        Some(Subscription::new(move || {
            observer.disconnect();
            sizes.take();
            drop(changed);
        }))
    });
    folded()
}
