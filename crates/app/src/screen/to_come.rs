//! What the page draws or does in place of a screen that has not landed yet. Three more stand-ins are where they are
//! used: `line.rs`, `warm_diff` in `pop_out.rs` and `guest_page` in `artifacts.rs`.
//!
//! `join-all` puts the real ones here, one after the other, until this file is empty. Each part names its original.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_browser::webview_types::{
    GuestImage, PanePlace, Webview, WebviewEvent, WebviewSetup, Webviews, WheelInput,
};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores_board::window::Answer;
use serde_json::Value;

use crate::messages::NOT_YET;

/// The answer of a part that is not there.
pub fn not_yet<T: 'static>() -> Answer<T> {
    let error = CaughtError {
        message: NOT_YET.to_owned(),
        ..CaughtError::default()
    };
    Box::pin(std::future::ready(Err(error)))
}

/// Where something comes that is not there yet.
#[component]
pub fn ToCome() -> Element {
    rsx! {
        div {
            class: "flex h-full items-center justify-center text-sm text-fg-muted",
            "data-testid": "not-available",
            {NOT_YET}
        }
    }
}

// The changes of a task: `ChangesPanel` and what is around it.

/// `fitTextarea`
pub fn fit_textarea(area: &web_sys::HtmlTextAreaElement) {
    const MAX_TEXT_HEIGHT_PX: i32 = 110;
    let style = area.style();
    // A style of an element that is there can always be set.
    let set = |name, value: &str| drop(style.set_property(name, value));
    set("overflow-y", "hidden");
    set("height", "auto");
    let height = area.scroll_height();
    set("height", &format!("{}px", height.min(MAX_TEXT_HEIGHT_PX)));
    set(
        "overflow-y",
        if height > MAX_TEXT_HEIGHT_PX {
            "auto"
        } else {
            "hidden"
        },
    );
}

// The page of a Browser pane, which a view of the system's web engine shows.

pub struct NoWebviews;

impl Webviews for NoWebviews {
    fn open(&self, _: WebviewSetup) -> Rc<dyn Webview> {
        Rc::new(Self)
    }
}

impl Webview for NoWebviews {
    fn load_url(&self, _: &str) -> Answer<()> {
        not_yet()
    }

    fn can_go_back(&self) -> bool {
        false
    }

    fn can_go_forward(&self) -> bool {
        false
    }

    fn url(&self) -> Option<String> {
        None
    }

    fn web_contents_id(&self) -> Option<i64> {
        None
    }

    fn capture_page(&self) -> Answer<GuestImage> {
        not_yet()
    }

    fn still_picture(&self) -> Answer<Option<String>> {
        Box::pin(std::future::ready(Ok(None)))
    }

    fn run_script(&self, _: &str) -> Answer<Value> {
        not_yet()
    }

    fn hear(&self, _: Rc<dyn Fn(&WebviewEvent)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn reload(&self) {}
    fn go_back(&self) {}
    fn go_forward(&self) {}
    fn send_wheel(&self, _: WheelInput) {}
    fn set_zoom_factor(&self, _: f64) {}
    fn place(&self, _: &PanePlace) {}
    fn close(&self) {}
}
