//! The workflows, each part by itself. The page `walks` is the stage that `scripts/port-walk.ts` plays on, and
//! `canvas` is a workflow of 100 tasks to pan, zoom, move and link by hand. `&theme=light` shows the light look, and
//! `&lang=de` another language.

#[path = "../../../board/examples/pages/app/mod.rs"]
mod app;
mod dialogs;
mod many;
mod others;
mod outside;
mod parts;
#[path = "../../../../pop-out/examples/pages/quiet_app.rs"]
mod quiet_app;
#[path = "../../../common/examples/pages/outside.rs"]
mod shared_outside;
mod stage;
mod walk_app;
mod window;

use dioxus::prelude::*;
use kangentic_i18n::{Locale, set_language};
use kangentic_ui_common::page;
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    dioxus::launch(all);
}

fn all() -> Element {
    let pages = vec![
        Page {
            name: "canvas",
            show: many::ManyTasks,
        },
        Page {
            name: "walks",
            show: stage::Walks,
        },
    ];
    use_hook(|| {
        set_theme();
        take_language();
    });
    rsx! {
        Pages { pages }
    }
}

/// The language the address asks for.
fn take_language() {
    let search = page::window().and_then(|window| window.location().search().ok());
    let search = search.unwrap_or_default();
    let mut asked = search.trim_start_matches('?').split('&');
    let code = asked.find_map(|part| part.strip_prefix("lang="));
    if let Some(locale) = code.and_then(Locale::from_code) {
        set_language(locale);
    }
}

/// Puts the look the address asks for on the page.
fn set_theme() {
    let Some(window) = page::window() else {
        return;
    };
    let is_light = window
        .location()
        .search()
        .is_ok_and(|search| search.contains("theme=light"));
    let root = window
        .document()
        .and_then(|document| document.document_element());
    if let Some(root) = root.filter(|_| is_light) {
        // Fails only for a class name with a space in it.
        let _ = root.class_list().add_1("theme-light");
    }
}
