//! The page that shows an artifact, with each way it can fail. The test answers in its place.
use serde_json::{Value, json};

use super::{
    LEAKY, USER_TEXT, assert_nothing_reported, clear_reports, close_task_window, expect_one_report,
    is_original, open_running_task, open_task_window, read_reports,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::steps::set_timeout;

/// Puts `window.__viewerPage` in place of the viewer's page.
///
/// `show` and each entry of `polls` is an answer. A text that starts with "throw" is thrown, and "held" waits for the test. `presence`
/// is what the page says when the app asks whether the viewer is there.
const PAGE_THAT_ANSWERS: &str = "(element) => {
  const page = { presence: 'present', polls: [], presenceAsks: 0, showAsks: 0, heldShows: [], heldPresences: [], heldPolls: [] };
  window.__viewerPage = page;
  page.show = { ok: true };
  const answer = (value, held) => {
    if (value === 'held') return new Promise((resolve) => { held.push(resolve); });
    if (typeof value === 'string') throw new Error(value);
    return value;
  };
  Object.assign(element, {
    getWebContentsId: () => 31,
    executeJavaScript: async (code) => {
      if (code.includes('.show(')) {
        page.showAsks += 1;
        return answer(page.show, page.heldShows);
      }
      if (code.includes('readyState')) {
        page.presenceAsks += 1;
        if (page.presence === 'gone') throw new Error('the page went away');
        return page.presence === 'held' ? answer('held', page.heldPresences) : page.presence;
      }
      if (code.includes('.next()')) {
        return page.polls.length === 0 ? new Promise(() => undefined) : answer(page.polls.shift(), page.heldPolls);
      }
      return undefined;
    },
  });
}";

/// The words of a version whose files are deleted. That happens, so nobody reports it.
const GONE: &str = "This version's files are gone.";
const NOT_LOADED: &str = "Couldn't load this artifact.";

struct Viewer {
    page: Page,
    webview: Locator,
    /// What the user reads when it failed.
    failure: Locator,
}

impl Viewer {
    #[track_caller]
    fn open() -> Self {
        let page = open_running_task();
        open_task_window(&page);
        page.get_by_test_id("artifacts-view-toggle").click();
        let webview = page.get_by_test_id("artifact-viewer-webview");
        // It opens on the only canvas, or on the list with its card.
        let card = page.get_by_test_id("artifacts-view-card").first();
        expect(&webview.or(&card)).to_have_count(1);
        if card.count() > 0 {
            card.click();
        }
        webview.wait_attached(15_000);
        webview.evaluate(PAGE_THAT_ANSWERS);
        let failure = page.get_by_test_id("artifact-viewer-failure");
        Self {
            page,
            webview,
            failure,
        }
    }

    /// Loads the page anew, and it answers like this. What is left out goes well.
    #[track_caller]
    fn load(&self, answers: &Value) {
        clear_reports(&self.page);
        self.webview.evaluate_with(
            "(element, answers) => {
              const usual = {
                show: { ok: true }, presence: 'present', polls: [], presenceAsks: 0, showAsks: 0, heldPresences: [], heldPolls: [],
              };
              Object.assign(window.__viewerPage, usual, answers);
              element.dispatchEvent(new Event('dom-ready'));
            }",
            answers,
        );
    }

    /// Loads the page anew and gives the answers that wait in `held`, all in one step. So the old answer comes before the app has drawn
    /// the new load and forgotten the old one.
    #[track_caller]
    fn load_and_answer(&self, held: &str, answer: &Value, next: &Value) {
        self.webview.evaluate_with(
            "(element, [held, answer, next]) => {
              const page = Object.assign(window.__viewerPage, next);
              element.dispatchEvent(new Event('dom-ready'));
              for (const resolve of page[held].splice(0)) resolve(answer);
            }",
            json!([held, answer, next]),
        );
    }

    /// Waits until one answer waits in this list.
    #[track_caller]
    fn until_held(&self, held: &str) {
        poll(|| {
            self.page
                .evaluate_with("(held) => window.__viewerPage[held].length", held)
        })
        .to_be(1);
    }

    /// How often the app has asked since the last load. `asks` is `showAsks` or `presenceAsks`.
    #[track_caller]
    fn asked(&self, asks: &str) -> Value {
        self.page
            .evaluate_with("(asks) => window.__viewerPage[asks]", asks)
    }

    #[track_caller]
    fn says(&self, words: &str) {
        expect(&self.failure).to_contain_text(words);
    }

    #[track_caller]
    fn says_nothing(&self) {
        expect(&self.failure).to_have_count(0);
    }

    #[track_caller]
    fn reports(&self, operation: &str) {
        expect_one_report(&self.page, "artifacts", operation, "Error");
    }

    #[track_caller]
    fn reports_nothing(&self) {
        assert_nothing_reported(&self.page);
    }

    /// The browser says that a load failed with this code.
    #[track_caller]
    fn fail_load(&self, error_code: i32, is_main_frame: bool) {
        self.webview.evaluate_with(
            "(element, [errorCode, isMainFrame]) => {
              const validatedURL = 'http://127.0.0.1/Fix Acme billing';
              element.dispatchEvent(Object.assign(new Event('did-fail-load'), { errorCode, isMainFrame, validatedURL }));
            }",
            json!([error_code, is_main_frame]),
        );
    }
}

fn failed(reason: &str) -> Value {
    json!({ "ok": false, "reason": reason, "detail": format!("{USER_TEXT} in canvas.json") })
}

fn failed_event(reason: &str) -> Value {
    json!({
        "type": "failed", "version": 2, "reason": reason, "detail": format!("{USER_TEXT} in canvas.json"),
    })
}

pub fn viewer_page_fails() {
    set_timeout(90_000);
    let viewer = Viewer::open();
    show_fails(&viewer);
    late_answers(&viewer);
    events_fail(&viewer);
    page_does_not_load(&viewer);
    viewer.page.get_by_test_id("artifacts-view-toggle").click();
    close_task_window(&viewer.page);
}

/// The app tells the page to show a version, and the answer is bad.
#[track_caller]
fn show_fails(viewer: &Viewer) {
    let thrown = format!("throw {USER_TEXT}");
    // An event says the same, and it is reported once.
    for reason in ["bad_manifest", "load_failed", "no_token"] {
        viewer.load(&json!({ "show": failed(reason), "polls": [[failed_event(reason)]] }));
        viewer.says(USER_TEXT);
        viewer.reports(&format!("viewer_{reason}"));
    }
    viewer.load(&json!({ "show": failed("not_found"), "polls": [[failed_event("not_found")]] }));
    viewer.says(GONE);
    viewer.reports_nothing();

    viewer.load(&json!({ "show": thrown, "presence": "missing" }));
    viewer.reports("viewer_script_missing");
    viewer.load(&json!({ "show": thrown, "presence": "present" }));
    viewer.reports("viewer_show");

    // The page went away, or is another one by now. Both the show and the poll ask for it.
    for presence in ["gone", "other_page"] {
        viewer.load(&json!({ "show": thrown, "presence": presence, "polls": ["throw"] }));
        poll(|| viewer.asked("presenceAsks")).to_be(2);
        viewer.says(NOT_LOADED);
        viewer.reports_nothing();
    }
}

/// The page loads again while an answer of the old load is on its way. That one counts no more.
#[track_caller]
fn late_answers(viewer: &Viewer) {
    // The new load is drawn, and then the old answer comes.
    viewer.load(&json!({ "show": "held" }));
    viewer.until_held("heldShows");
    viewer.load(&json!({ "show": { "ok": true } }));
    poll(|| viewer.asked("showAsks")).to_be(1);
    viewer.page.evaluate_with(
        "(answer) => { for (const resolve of window.__viewerPage.heldShows.splice(0)) resolve(answer); }",
        failed("load_failed"),
    );
    viewer.says_nothing();
    viewer.reports_nothing();

    // The old answer comes first. Each load asks for a show, so two mean that the new one is there.
    let shows = json!({ "show": { "ok": true } });
    viewer.load(&json!({ "show": "held" }));
    viewer.until_held("heldShows");
    viewer.load_and_answer("heldShows", &failed("load_failed"), &shows);
    expect_second_load_is_well(viewer);

    // The same for the answer whether the viewer is there, after a show that threw.
    viewer.load(&json!({ "show": format!("throw {USER_TEXT}"), "presence": "held" }));
    viewer.until_held("heldPresences");
    let shows_and_is_there = json!({ "show": { "ok": true }, "presence": "present" });
    viewer.load_and_answer("heldPresences", &json!("present"), &shows_and_is_there);
    expect_second_load_is_well(viewer);

    // And for events.
    viewer.load(&json!({ "polls": ["held"] }));
    viewer.until_held("heldPolls");
    viewer.load_and_answer(
        "heldPolls",
        &json!([failed_event("load_failed")]),
        &json!({}),
    );
    expect_second_load_is_well(viewer);
}

#[track_caller]
fn expect_second_load_is_well(viewer: &Viewer) {
    poll(|| viewer.asked("showAsks")).to_be(2);
    viewer.says_nothing();
    viewer.reports_nothing();
}

/// The app asks the page for its events, again and again.
#[track_caller]
fn events_fail(viewer: &Viewer) {
    // One event fails, and the one after it is still heard. On 0.74.0 the app throws at a pick. The port cannot read one whose title is no
    // text, and leaves out one of a kind it does not know.
    let pick = |title: Value| {
        json!({
            "type": "pick", "pickId": 1, "board": 0, "boardTitle": title, "frameUrl": "", "x": 1, "y": 1,
        })
    };
    let last = failed_event("not_found");
    if is_original() {
        viewer.page.evaluate(
            "() => { window.__realPickElement = window.electronAPI.localArtifacts.pickElement; }",
        );
        viewer.page.evaluate_with(
            "(words) => { window.electronAPI.localArtifacts.pickElement = () => { throw new TypeError(words); }; }",
            LEAKY,
        );
        viewer.load(&json!({ "polls": [[pick(json!(USER_TEXT)), last]] }));
    } else {
        let unknown = json!({ "type": "of-a-later-version", "text": USER_TEXT });
        let unreadable = pick(json!({ "text": USER_TEXT }));
        viewer.load(&json!({ "polls": [[unknown, unreadable, last]] }));
    }
    viewer.says(GONE);
    expect_one_report(&viewer.page, "artifacts", "viewer_event", "TypeError");
    if is_original() {
        viewer.page.evaluate(
            "() => { window.electronAPI.localArtifacts.pickElement = window.__realPickElement; }",
        );
    }

    // A poll that fails is made again. Three in a row are too many.
    viewer.load(&json!({ "polls": ["throw", "throw", [last]] }));
    viewer.says(GONE);
    viewer.reports_nothing();
    let thrown = format!("throw {USER_TEXT}");
    viewer.load(&json!({ "polls": [thrown, thrown, thrown] }));
    viewer.reports("viewer_events_lost");

    // Four of them with an answer in between are not. After each one the app asks whether the viewer is there.
    let live = json!({ "type": "live", "board": 0 });
    viewer.load(&json!({ "polls": ["throw", "throw", [live], "throw", "throw", [last]] }));
    viewer.says(GONE);
    assert_eq!(viewer.asked("presenceAsks"), 4);
    viewer.reports_nothing();
}

#[track_caller]
fn page_does_not_load(viewer: &Viewer) {
    viewer.load(&json!({}));
    viewer.says_nothing();
    // One that was stopped, and one of a frame inside.
    viewer.fail_load(-3, true);
    viewer.fail_load(-102, false);
    viewer.says_nothing();
    viewer.reports_nothing();

    viewer.fail_load(-102, true);
    viewer.says(NOT_LOADED);
    viewer.reports("viewer_page_load");
    let reports = read_reports(&viewer.page);
    let facts = json!({ "viewer_page": { "error_code": -102 } });
    assert_eq!(reports[0]["contexts"], facts);
}
