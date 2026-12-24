//! How high a card of the canvas is: a guess until it is drawn, and then what it measures.

use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_domain::js;
use kangentic_shared_types::{AppConfigCardDensity, WorkflowTaskPlace};

const ESTIMATED_DONE_CARD_HEIGHT: f64 = 100.0;

#[must_use]
pub fn estimated_card_height(place: WorkflowTaskPlace, density: AppConfigCardDensity) -> f64 {
    if place == WorkflowTaskPlace::Done {
        return ESTIMATED_DONE_CARD_HEIGHT;
    }
    match density {
        AppConfigCardDensity::Compact => 88.0,
        AppConfigCardDensity::Default => 150.0,
        AppConfigCardDensity::Comfortable => 168.0,
    }
}

/// The measured heights by card. The same `Rc` as long as none changed.
pub type MeasuredHeights = Rc<HashMap<String, f64>>;

/// Takes in what cards measure now. A card with no height is not drawn, and keeps what it had.
#[must_use]
pub fn with_measured_heights<'a>(
    current: &MeasuredHeights,
    measured: impl IntoIterator<Item = (&'a str, f64)>,
) -> MeasuredHeights {
    let mut next = Rc::clone(current);
    for (key, height) in measured {
        let height = js::round(height);
        if height > 0.0 && next.get(key) != Some(&height) {
            Rc::make_mut(&mut next).insert(key.to_owned(), height);
        }
    }
    next
}
