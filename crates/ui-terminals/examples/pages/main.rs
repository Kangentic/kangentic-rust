//! The terminals and the monitor by themselves, with made-up data. Nothing here reaches an app.
//!
//! The page `walks` is the stage that `scripts/port-walk.ts` plays on. `&theme=light` shows the light look.

mod app;
mod stage;

use dioxus::prelude::*;
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(all);
}

fn all() -> Element {
    let pages = vec![Page {
        name: "walks",
        show: stage::Walks,
    }];
    use_hook(set_theme);
    rsx! {
        Pages { pages }
    }
}

fn from_address(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let mut pairs = search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='));
    pairs
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_owned())
}

/// Puts the look the address asks for on the page.
fn set_theme() {
    let root = web_sys::window().and_then(|window| window.document()?.document_element());
    if let (Some(root), Some("light")) = (root, from_address("theme").as_deref()) {
        // Fails only for a class name with a space in it.
        let _ = root.class_list().add_1("theme-light");
    }
}
