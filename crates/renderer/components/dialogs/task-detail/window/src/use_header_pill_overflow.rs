//! Which buttons of a window's header go into its menu, because the title needs the room:
//! `useHeaderPillOverflow.ts`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_ui_common::page::{self, ElementRef, SizeWatch};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;
use serde::Deserialize;
use wasm_bindgen::JsCast;

const GAP_PX: f64 = 12.0;
const HEADER_PADDING_X_PX: f64 = 32.0;
/// Between the four parts of the header.
const OUTER_GAP_TOTAL_PX: f64 = GAP_PX * 3.0;
const TITLE_RESERVE_BUFFER_PX: f64 = 8.0;
const TITLE_SUFFIX_GAP_PX: f64 = 6.0;
/// So much of a long title always shows.
const TITLE_FLOOR_CHARS: f64 = 50.0;

/// A button of the header. The one with the lowest priority goes first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HeaderPillSpec {
    pub id: String,
    pub priority: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeaderOverflowMeasurements {
    pub header_width: f64,
    pub leading_width: f64,
    pub trailing_width: f64,
    /// Of the whole title, also where it is cut off.
    pub title_natural_width: f64,
    pub title_char_count: u32,
    /// What stands behind the title, with its gap.
    #[serde(default)]
    pub title_suffix_width: f64,
    /// Of every button that was drawn before.
    pub pill_widths: HashMap<String, f64>,
}

/// The buttons that do not fit. One that was never measured stays, so that it is drawn and can be.
#[must_use]
pub fn compute_hidden_pills(
    pills: &[HeaderPillSpec],
    measurements: &HeaderOverflowMeasurements,
) -> IndexSet<String> {
    let title_width = measurements.title_natural_width;
    let average_char_width = title_width / f64::from(measurements.title_char_count.max(1));
    let title_floor = title_width.min(TITLE_FLOOR_CHARS * average_char_width);
    let title_reserve = title_floor + TITLE_RESERVE_BUFFER_PX + measurements.title_suffix_width;
    let available = measurements.header_width
        - HEADER_PADDING_X_PX
        - measurements.leading_width
        - measurements.trailing_width
        - title_reserve
        - OUTER_GAP_TOTAL_PX;

    let mut ordered: Vec<&HeaderPillSpec> = pills.iter().collect();
    ordered.sort_by_key(|pill| std::cmp::Reverse(pill.priority));
    let mut keep: IndexSet<&str> = IndexSet::new();
    let mut used = 0.0;
    for pill in ordered {
        let Some(width) = measurements.pill_widths.get(&pill.id) else {
            keep.insert(&pill.id);
            continue;
        };
        let projected = used + width + if keep.is_empty() { 0.0 } else { GAP_PX };
        if projected <= available {
            keep.insert(&pill.id);
            used = projected;
        }
    }
    let hidden = pills.iter().filter(|pill| !keep.contains(pill.id.as_str()));
    hidden.map(|pill| pill.id.clone()).collect()
}

/// The parts of the header that are measured.
#[derive(Clone, PartialEq)]
pub struct HeaderRefs {
    pub header: ElementRef,
    pub leading: ElementRef,
    pub trailing: ElementRef,
    pub title: ElementRef,
    /// Holds the buttons, each with its id in `data-pill-id`.
    pub pills: ElementRef,
    /// What stands behind the title, when anything does.
    pub title_suffix: Option<ElementRef>,
}

/// The ids of the buttons to put in the menu now. It measures again when a button has another of the `labels`, and
/// nothing while `frozen`.
pub fn use_header_pill_overflow(
    refs: &HeaderRefs,
    pills: &[HeaderPillSpec],
    labels: Vec<String>,
    frozen: bool,
) -> IndexSet<String> {
    let mut hidden = use_signal(IndexSet::new);
    let widths = use_hook(|| Rc::new(RefCell::new(HashMap::<String, f64>::new())));
    let refs = refs.clone();
    use_effect_on(
        (pills.to_vec(), labels, frozen),
        move |(pills, _, frozen)| {
            let parts = (!frozen).then(|| HeaderParts::of(&refs)).flatten()?;
            let pills = pills.clone();
            let watched = parts.clone();
            let mut recompute = move || {
                let next = compute_hidden_pills(&pills, &parts.measure(&mut widths.borrow_mut()));
                // The same buttons in another order are no change.
                if *hidden.peek() != next {
                    hidden.set(next);
                }
            };
            recompute();
            let watch = SizeWatch::new(recompute)?;
            for part in [
                &watched.header,
                &watched.leading,
                &watched.trailing,
                &watched.title,
            ] {
                watch.watch(part);
            }
            Some(Subscription::new(move || drop(watch)))
        },
    );
    hidden()
}

#[derive(Clone)]
struct HeaderParts {
    header: web_sys::Element,
    leading: web_sys::Element,
    trailing: web_sys::Element,
    title: web_sys::Element,
    pills: web_sys::Element,
    title_suffix: Option<web_sys::Element>,
}

/// `offsetWidth`
fn offset_width(element: &web_sys::Element) -> f64 {
    let element = element.dyn_ref::<web_sys::HtmlElement>();
    element.map_or(0.0, |element| f64::from(element.offset_width()))
}

impl HeaderParts {
    /// `None` while one of them is not drawn, as in the original.
    fn of(refs: &HeaderRefs) -> Option<Self> {
        Some(Self {
            header: refs.header.get()?,
            leading: refs.leading.get()?,
            trailing: refs.trailing.get()?,
            title: refs.title.get()?,
            pills: refs.pills.get()?,
            title_suffix: refs.title_suffix.as_ref().and_then(ElementRef::get),
        })
    }

    /// `widths` keeps the width of a button that is in the menu now.
    fn measure(&self, widths: &mut HashMap<String, f64>) -> HeaderOverflowMeasurements {
        for pill in page::all_in(&self.pills, ":scope > [data-pill-id]") {
            if let Some(id) = pill
                .get_attribute("data-pill-id")
                .filter(|id| !id.is_empty())
            {
                widths.insert(id, offset_width(&pill));
            }
        }
        let title = self.title.text_content().unwrap_or_default();
        HeaderOverflowMeasurements {
            header_width: f64::from(self.header.client_width()),
            leading_width: offset_width(&self.leading),
            trailing_width: offset_width(&self.trailing),
            title_natural_width: f64::from(self.title.scroll_width()),
            title_char_count: u32::try_from(title.chars().count()).unwrap_or(u32::MAX),
            title_suffix_width: self
                .title_suffix
                .as_ref()
                .map_or(0.0, |suffix| offset_width(suffix) + TITLE_SUFFIX_GAP_PX),
            pill_widths: widths.clone(),
        }
    }
}
