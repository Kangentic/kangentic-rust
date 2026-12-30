//! When the core says that the graphics card cannot be used, a terminal draws without it from the start and does not try. The browser
//! here has WebGL, so only that word of the core can be the reason.
use serde_json::json;

use crate::counted::present;
use crate::expect::poll;
use crate::locator::Find;
use crate::one_agent::OneAgent;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "a terminal mounts on the DOM renderer with no retry when the status says WebGL is off",
    draws_without_the_card,
)]);

fn draws_without_the_card() {
    set_timeout(45_000);
    let page = OneAgent {
        before: "window.__mockGpuWebglAvailable = false;
          window.__mockGpuWebglFeatureStatus = 'disabled_off';"
            .to_owned(),
        config: json!({ "terminalPanelVisible": true }),
        lane: Some("Executing"),
        activity: Some("thinking"),
        size: Some((1600, 1000)),
        ..OneAgent::default()
    }
    .launch();

    let pane = page.get_by_test_id("terminal-session-pane");
    pane.wait_visible(15_000);
    pane.locator(".xterm-helper-textarea")
        .first()
        .wait_attached(10_000);
    let session = present(
        pane.get_attribute("data-session-id"),
        "session of the terminal panel",
    );

    // How it is drawn, and whether it will try the card later. It has no line in the report until it is there.
    let report = || -> Option<(String, bool)> {
        page.read(
            "(session) => {
              const status = window.__kangenticTestModules.terminalWebgl.getTerminalRendererReport()[session];
              return status ? [status.renderer, status.retryArmed] : null;
            }",
            &session,
        )
    };
    poll(report)
        .timeout(10_000)
        .to_be(Some(("dom".to_owned(), false)));
}
