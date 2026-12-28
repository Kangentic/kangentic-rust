//! The two screens of the developer tools with an app that is not there, and a page that the inspection server can read.

mod fake_app;
mod inspected;
mod stage;

use dioxus::prelude::*;
use kangentic_devtools_screens::preload::install_devtools_preload_hooks;
use kangentic_devtools_screens::preload::page_log::PageLog;
use kangentic_ui_kit::pages::{Page, Pages};

fn main() {
    kangentic_ui_kit::make_room_for_patches();
    install_devtools_preload_hooks(PageLog::layer());
    dioxus::launch(app);
}

fn app() -> Element {
    let pages = vec![
        Page {
            name: "walks",
            show: stage::Walks,
        },
        Page {
            name: "inspected",
            show: inspected::Inspected,
        },
    ];
    rsx! {
        Pages { pages }
    }
}
