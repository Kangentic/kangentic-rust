//! The settings panel as the window shows it. Its code is loaded the first time it opens, with nothing until then:
//! `AppLayout.tsx`.

use dioxus::prelude::*;
use kangentic_ui_common::chunk;
use kangentic_ui_common::chunk_loader::{Chunk, Loaded};

use super::settings_panel;

static SETTINGS: Chunk<()> = chunk!("settings", draw_settings: ());

fn draw_settings((): ()) -> Element {
    rsx! {
        settings_panel::SettingsPanel {}
    }
}

#[component]
pub fn SettingsPanel() -> Element {
    rsx! {
        Loaded { chunk: &SETTINGS, given: (), waits: rsx! {} }
    }
}
