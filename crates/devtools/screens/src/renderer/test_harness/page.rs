//! The browser behind the test panel. No decisions in here. A test runs natively, where there is no page.

use std::collections::HashSet;

use dioxus::prelude::*;
use js_sys::{Math, Reflect};
use kangentic_ui_common::page;
use wasm_bindgen::JsCast as _;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, Storage};

use super::seeding::{Seed, SeedPage};

/// Whether the panel is folded to its icon. A new preview has an empty storage, so there it starts open.
const COLLAPSED_STORAGE_KEY: &str = "kangentic.devTestHarness.collapsed";

fn storage() -> Option<Storage> {
    page::window()?.local_storage().ok()?
}

pub fn read_collapsed() -> bool {
    let kept = storage().and_then(|storage| storage.get_item(COLLAPSED_STORAGE_KEY).ok()?);
    kept.as_deref() == Some("true")
}

/// With a blocked storage the panel still folds, only not across a reload.
pub fn write_collapsed(is_collapsed: bool) {
    if let Some(storage) = storage() {
        // A blocked storage only forgets it.
        let _ = storage.set_item(COLLAPSED_STORAGE_KEY, &is_collapsed.to_string());
    }
}

/// Where a pointer is. It can be between two whole pixels, and `web-sys` reads `clientX` as a whole number.
pub fn pointer_at(event: &web_sys::Event) -> (f64, f64) {
    let read = |name: &str| {
        let value = Reflect::get(event, &name.into()).ok();
        value.and_then(|value| value.as_f64()).unwrap_or_default()
    };
    (read("clientX"), read("clientY"))
}

/// The page, and the buttons in it that work now.
pub struct HarnessPage {
    pub working: Signal<HashSet<Seed>>,
}

impl SeedPage for HarnessPage {
    fn random(&self) -> f64 {
        Math::random()
    }

    fn draw_card(&self, hue: &dyn Fn() -> u32, caption: &str) -> Option<String> {
        let canvas = page::document()?.create_element("canvas").ok()?;
        let canvas = canvas.dyn_into::<HtmlCanvasElement>().ok()?;
        canvas.set_width(240);
        canvas.set_height(140);
        let context = canvas.get_context("2d").ok()??;
        let context = context.dyn_into::<CanvasRenderingContext2d>().ok()?;
        context.set_fill_style_str(&format!("hsl({}, 55%, 45%)", hue()));
        context.fill_rect(0.0, 0.0, 240.0, 140.0);
        context.set_fill_style_str("rgba(255, 255, 255, 0.94)");
        context.set_font("bold 20px sans-serif");
        context.fill_text(caption, 16.0, 78.0).ok()?;
        canvas.to_data_url_with_type("image/png").ok()
    }

    fn show_work(&self, seed: Seed, works: bool) {
        let mut working = self.working;
        if works {
            working.write().insert(seed);
        } else {
            working.write().remove(&seed);
        }
    }
}
