//! What a failed component shows and tells the core: `ErrorBoundary.tsx` and `PanelErrorBoundary.tsx`.

use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use futures_util::FutureExt;
use kangentic_ui_common::error_boundary::ErrorBoundary;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_common::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use serde_json::json;

struct Development;

impl Outside for Development {
    fn can_restart_app(&self) -> bool {
        true
    }
}

#[component]
fn Fails(text: String) -> Element {
    Err(std::io::Error::other(text))?
}

/// Draws the page, and lets everything it started run.
fn shown(page: fn() -> Element) -> (String, Vec<(&'static str, serde_json::Value)>) {
    let core = FakeCore::default();
    let given = core.clone();
    let mut dom = VirtualDom::new_with_props(
        move |page: fn() -> Element| {
            let core = given.clone();
            use_core_provider(move || Core::new(core));
            use_outside_provider(|| Rc::new(Development));
            page()
        },
        page,
    );
    dom.rebuild_in_place();
    for _ in 0..8 {
        dom.wait_for_work().now_or_never();
        dom.render_immediate(&mut NoOpMutations);
    }
    (dioxus_ssr::render(&dom), core.asked())
}

#[test]
fn the_window_shows_what_went_wrong_and_reports_it() {
    let (html, asked) = shown(|| {
        rsx! {
            ErrorBoundary { Fails { text: "no such column" } }
        }
    });
    for text in [
        "Something went wrong",
        "no such column",
        "Reload",
        "Try again",
        "Restart",
    ] {
        assert!(html.contains(text), "{text} in {html}");
    }
    let expected = [
        ("session:setFocused", json!({ "sessionIds": [] })),
        (
            "analytics:trackRendererError",
            json!({ "message": "no such column", "context": { "boundary": "root" } }),
        ),
    ];
    assert_eq!(asked, expected);
}

#[test]
fn a_panel_names_itself_and_leaves_the_rest() {
    let (html, asked) = shown(|| {
        rsx! {
            ErrorBoundary {
                p { "The rest" }
                PanelErrorBoundary { panel: "Changes", label: "änderungen", Fails { text: "no such file" } }
            }
        }
    });
    for text in [
        "The rest",
        "Failed to load the änderungen",
        "no such file",
        "Retry",
    ] {
        assert!(html.contains(text), "{text} in {html}");
    }
    assert!(!html.contains("Something went wrong"));
    let context = json!({ "boundary": "panel", "panel": "Changes" });
    let expected = json!({ "message": "no such file", "context": context });
    assert_eq!(asked, [("analytics:trackRendererError", expected)]);
}

#[test]
fn a_panel_whose_code_did_not_load_offers_to_reload() {
    let (html, _) = shown(|| {
        rsx! {
            PanelErrorBoundary { Fails { text: "Failed to fetch dynamically imported module: /a.js" } }
        }
    });
    assert!(html.contains("Failed to load the panel"), "{html}");
    let button = html.split("panel-error-retry").nth(1).expect("a button");
    assert!(button.contains("Reload") && !button.contains("Retry"), "{button}");
}
