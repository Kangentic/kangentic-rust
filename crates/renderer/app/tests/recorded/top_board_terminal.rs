//! Which terminal gets the keyboard back when what covered the board closes.

use kangentic_ui_app::main_window::focus_top_board_terminal::*;
use kangentic_ui_utils_board::page::Element;
use serde::Deserialize;
use serde_json::Value;

use crate::check;
use crate::fake_page::FakePage;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    id: String,
    z_index: f64,
    #[serde(default)]
    parked: bool,
    retained_project_id: Option<String>,
}

impl Window {
    fn is_dormant(&self) -> bool {
        self.parked || self.retained_project_id.is_some()
    }
}

#[test]
fn the_terminal_under_what_closed() {
    check("top-board-terminal", |case| {
        let input: Value = case.argument(0);
        let page = FakePage::new(input["page"].clone());
        let windows: Vec<Window> = serde_json::from_value(input["windows"].clone()).unwrap();
        let windows: Vec<BoardWindow<'_>> = windows
            .iter()
            .map(|window| BoardWindow {
                id: &window.id,
                z_index: window.z_index,
                is_dormant: window.is_dormant(),
            })
            .collect();
        let is = |key: &str| input[key].as_bool().unwrap();
        let cover = BoardCover {
            windows: &windows,
            focused_window_id: input["focusedWindowId"].as_str(),
            is_overlay_open: is("isOverlayOpen"),
            is_app_page_showing: is("isAppPageShowing"),
            command_bar_visible: is("commandBarVisible"),
        };
        if let Some(terminal) = top_board_terminal(&page, &cover) {
            terminal.focus();
        }
        page.log()
    });
}
