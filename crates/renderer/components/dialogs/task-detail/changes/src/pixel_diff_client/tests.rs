//! Which comparisons run: the two cases of `tests/ui/task-detail-changes-image-diff.spec.ts` that count what the
//! original's worker is sent. Decoding a picture needs a browser, so none of these comparisons gets that far.

use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::pending;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::DiffImageSide;
use serde_json::json;

use self::shared::{FakeApp, Queue};
use super::{DecodedSide, KEPT_BYTES, PixelDiffOutcome, Sides, compute_pixel_diff};
use crate::app::{ChangesApp, ChangesParts, Elsewhere};
use crate::diff_content::BrowserImages;

#[path = "../../../window/tests/shared/mod.rs"]
mod shared;

struct Nowhere;

impl Elsewhere for Nowhere {}

fn app() -> ChangesApp {
    let fake = FakeApp::new(Rc::new(Queue::default()));
    ChangesApp::new(ChangesParts {
        core: Core::new(fake.core.clone()),
        window: fake.window.clone(),
        configs: fake.configs.clone(),
        images: Rc::new(BrowserImages),
        scrolls: Default::default(),
        elsewhere: Rc::new(Nowhere),
    })
}

fn side(data_url: &str) -> DecodedSide {
    let side =
        json!({ "kind": "image", "dataUrl": data_url, "size": 4, "width": 64, "height": 64 });
    let side: Shared<DiffImageSide> = Shared::new(serde_json::from_value(side).unwrap());
    DecodedSide::of(Some(&side)).unwrap()
}

fn pair(name: &str) -> Sides {
    (
        side(&format!("{name} before")),
        side(&format!("{name} after")),
    )
}

fn outcome(mask: &str) -> PixelDiffOutcome {
    PixelDiffOutcome::Done {
        mask_url: Shared::new(mask.to_owned()),
        changed_pixels: 1331.0,
        total_pixels: 4096.0,
    }
}

#[test]
fn who_asks_for_a_pair_while_it_is_compared_waits_for_the_same_comparison() {
    let app = app();
    let first = pair("first");
    let running = pending().boxed_local().shared();
    let entry = (first.clone(), running.clone());
    app.pixel_diffs().running.borrow_mut().push(entry);
    let second = compute_pixel_diff(&app, &first, false);
    assert!(second.ptr_eq(&running));
    assert_eq!(app.pixel_diffs().running.borrow().len(), 1);
}

#[test]
fn a_pair_that_was_compared_is_not_compared_again() {
    let app = app();
    let (first, second) = (pair("first"), pair("second"));
    let known = outcome("first");
    app.pixel_diffs().keep(first.clone(), known.clone());
    app.pixel_diffs().keep(second, outcome("second"));
    let again = compute_pixel_diff(&app, &first, false);
    assert_eq!(again.now_or_never(), Some(known));
    assert!(app.pixel_diffs().running.borrow().is_empty());
}

#[test]
fn the_oldest_results_go_when_they_take_too_much() {
    let app = app();
    let (first, second) = (pair("first"), pair("second"));
    app.pixel_diffs().keep(first.clone(), outcome("first"));
    app.pixel_diffs()
        .keep(second.clone(), outcome(&"m".repeat(KEPT_BYTES)));
    assert_eq!(app.pixel_diffs().kept(&first), None);
    assert!(app.pixel_diffs().kept(&second).is_some());
}
