//! Every tab of the settings scrolls to its end in the smallest window. There it shows little more than one card, so what cannot be
//! scrolled is a setting that nobody can reach. A new tab is looked at by itself.
use serde::Deserialize;

use crate::app::{WINDOW_FLOOR, create_project, launch_page, open_settings, run_id};
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "every tab and the tab list scroll to their end at the 964x600 window floor",
    scrolls_to_its_end,
)]);

/// The cards of a tab, without a card inside of another one.
const CARDS: &str = "section[aria-label]:not(section[aria-label] *)";
const TABS: &str = r#"[data-testid^="settings-tab-"]"#;

/// A part that scrolls, after it was scrolled to its end.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct End {
    overflow: String,
    is_higher: bool,
    is_wider: bool,
    bottom: f64,
    /// Where the last thing in it ends.
    last_bottom: f64,
}

#[track_caller]
fn scroll_to_end(part: &Locator, things: &str) -> End {
    let end = part.evaluate_with(
        "(part, things) => {
          part.scrollTop = part.scrollHeight;
          return {
            overflow: getComputedStyle(part).overflowY,
            isHigher: part.scrollHeight > part.clientHeight,
            isWider: part.scrollWidth > part.clientWidth + 1,
            bottom: part.getBoundingClientRect().bottom,
            lastBottom: [...part.querySelectorAll(things)].at(-1).getBoundingClientRect().bottom,
          };
        }",
        things,
    );
    serde_json::from_value(end).expect("the end of a part")
}

fn scrolls_to_its_end() {
    let page = launch_page();
    create_project(&page, &format!("Settings Scroll Test {}", run_id()));
    page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);
    open_settings(&page);

    let list = page.get_by_test_id("settings-tab-list");
    let end = scroll_to_end(&list, TABS);
    assert_eq!(end.overflow, "auto");
    assert!(end.is_higher, "all tabs fit, so this shows nothing");
    assert!(
        end.last_bottom <= end.bottom + 1.0,
        "the last tab ends at {}, and the list at {}",
        end.last_bottom,
        end.bottom
    );

    let ids = list
        .locator(TABS)
        .evaluate_all("(tabs) => tabs.map((tab) => tab.getAttribute('data-testid'))");
    let ids: Vec<String> = serde_json::from_value(ids).expect("the ids of the tabs");
    assert!(ids.len() > 15, "only {ids:?}");

    let content = page.get_by_test_id("settings-content");
    let mut high_tabs = 0;
    for id in &ids {
        page.get_by_test_id(id).click();
        expect(&content.locator("section[aria-label]").first()).to_be_visible();
        let end = scroll_to_end(&content, CARDS);
        assert_eq!(end.overflow, "auto", "{id}");
        assert!(
            end.last_bottom <= end.bottom + 1.0,
            "{id}: the last card ends at {}, and the tab at {}",
            end.last_bottom,
            end.bottom
        );
        assert!(!end.is_wider, "{id} scrolls to the side");
        high_tabs += u32::from(end.is_higher);
    }
    assert!(high_tabs > 5, "only {high_tabs} tabs had to scroll");
}
