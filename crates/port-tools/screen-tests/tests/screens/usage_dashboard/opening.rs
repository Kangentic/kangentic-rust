//! The ways in and out of the page. It is either in the app or in a window of its own, and never in both.
use serde_json::json;

use super::{App, FIGURES};
use crate::expect::{expect, poll};

pub fn by_rail_and_keys() {
    let app = App::on_usage(&[]);
    let stats = app.get("stats-page");
    // In Live the tiles for tokens and cost show running sessions only, and there are none. This one has a figure of the answer.
    expect(&app.get("kpi-tool-calls-value"))
        .timeout(FIGURES)
        .to_contain_text("315");
    expect(&app.get("kpi-sessions")).to_be_visible();
    expect(&app.get("chart-burn-rate")).to_be_visible();
    app.get("usage-stats-button").click();
    stats.wait_hidden(5_000);

    app.open_usage();
    app.page.press("Escape");
    stats.wait_hidden(5_000);

    app.page.press("Control+Shift+U");
    stats.wait_visible(5_000);
    app.page.press("Control+Shift+U");
    stats.wait_hidden(5_000);
}

pub fn without_a_project() {
    let app = App::open(&["window.__mockPreConfigure(() => ({ currentProjectId: null }));"]);
    app.open_usage();
    app.expect_words("stats-scope-trigger", "All Projects");
    app.expect_question_for_all();
}

impl App {
    /// Tells the app that the usage page is in a window of its own, as the core does.
    #[track_caller]
    fn report_own_window(&self) {
        self.page
            .evaluate("() => { window.__zustandStores.popOut.getState().setOpen(['stats']); }");
    }

    /// Waits until the app has asked for its window, once, and to `open` or to `focus` it.
    #[track_caller]
    fn expect_window_call(&self, kind: &str) {
        let count = || {
            self.page
                .evaluate("() => window.__mockPopOut.getCalls().length")
        };
        poll(count).timeout(3_000).to_be(1);
        let calls = self.page.evaluate("() => window.__mockPopOut.getCalls()");
        assert_eq!(
            calls,
            json!([{ "type": kind, "kind": "stats", "params": {} }])
        );
    }
}

pub fn rail_focuses_its_window() {
    let app = App::on_board(&[]);
    app.report_own_window();
    let button = app.get("usage-stats-button");
    expect(&button).to_have_accessible_description("Focus usage stats window");
    // The rail stays on what this window shows.
    expect(&button).to_have_attribute("data-active", "false");
    expect(&app.get("app-rail-projects")).to_have_attribute("data-active", "true");
    button.click();
    app.expect_window_call("focus");
    expect(&app.get("stats-page")).not().to_be_visible();
}

pub fn closes_for_its_window() {
    let app = App::on_usage(&[]);
    app.report_own_window();
    app.get("stats-page").wait_hidden(5_000);
}

pub fn button_opens_its_window() {
    let app = App::on_usage(&[]);
    let button = app.get("pop-out-button-stats");
    expect(&button).to_be_visible();
    expect(&button).to_have_accessible_name("Open in new window");
    button.click();
    app.expect_window_call("open");
}
