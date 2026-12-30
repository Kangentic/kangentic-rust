//! The first screen, before there is a project: what it says about git and the agents, and its mascot.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use crate::app::{WINDOW, load_app, mock_page};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Welcome screen readiness > ready: names the found agent, collapses the setup panel, and enables the CTA with the ready subtext",
        ready,
    ),
    (
        "Welcome screen readiness > blocked (no agent found): CTA stays enabled, panel auto-expands, blocked subtext shown",
        blocked,
    ),
    (
        "Welcome screen readiness > a signed-out agent beside a ready one does not block: the panel stays collapsed and counts the ready one",
        signed_out_beside_ready,
    ),
    (
        "Welcome screen readiness > signed out: readiness line names the specific agent and the panel auto-expands",
        signed_out,
    ),
    (
        "Welcome screen readiness > multiple agents found: readiness line summarizes by count, not by naming each one",
        several_agents,
    ),
    (
        "Welcome screen readiness > the mascot waves once on arrival then settles into the idle blink loop",
        mascot_waves_once,
    ),
    (
        "Welcome screen readiness > with the Animations setting off, the mascot rests on the canonical frame",
        mascot_without_animations,
    ),
    (
        "Welcome screen readiness > under prefers-reduced-motion, the mascot rests on the canonical frame",
        mascot_with_reduced_motion,
    ),
    (
        "Welcome screen readiness > ember theme: the CTA text uses the accent-on token, not hardcoded white",
        ember_theme,
    ),
    (
        "Welcome screen readiness > the setup panel separates core tooling from agent CLIs",
        core_and_agents,
    ),
    (
        "Welcome screen readiness > clicking anywhere on the readiness row toggles the panel",
        click_on_the_row,
    ),
    (
        "Welcome screen readiness > the setup toggle expands and collapses the panel manually",
        click_on_the_toggle,
    ),
    (
        "Welcome screen readiness > the footer links sit on one row and each opens its own URL externally",
        footer_links,
    ),
]);

const LOOK_AROUND: &str = "You can look around now and install an agent later.";

/// What the app does when its setting for animations is off. A setting that is off from the start never puts the class there,
/// because only a change does. The root element may not be there yet when a script runs this early, so it does it twice.
const NO_MOTION: &str = "(() => {
  const apply = () => document.documentElement?.classList.add('no-motion');
  apply();
  document.addEventListener('DOMContentLoaded', apply);
})();";

/// The screen on a computer with these agents and settings.
#[track_caller]
fn launch_on(agents: &Value, config: Option<&Value>, script: &str, media: Option<&Media>) -> Page {
    let mut first = format!("window.__mockAgentListOverrides = {agents};\n");
    if let Some(config) = config {
        first.push_str(&format!("window.__mockConfigOverrides = {config};\n"));
    }
    first.push_str(script);
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = mock_page(&how, &[&first], &[]);
    if let Some(media) = media {
        page.emulate_media(media);
    }
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

#[track_caller]
fn launch_with_agents(agents: &Value) -> Page {
    launch_on(agents, None, "", None)
}

fn mascot_of(page: &Page) -> Locator {
    page.get_by_role(&Role::named("img", "Pixel-art Kangentic mascot"))
}

/// Waits until the wave is over. How long it takes is up to the package that draws it.
#[track_caller]
fn expect_blink_loop(mascot: &Locator) {
    poll(|| mascot.get_attribute("class").unwrap_or_default())
        .until(|class| class.contains("overseer--blink-loop"));
}

/// A computed style of the frame on which the mascot rests.
#[track_caller]
fn style_of_rest_frame(mascot: &Locator, name: &str) -> Value {
    mascot
        .locator(".overseer-frame--rest")
        .evaluate_with("(element, name) => getComputedStyle(element)[name]", name)
}

fn ready() {
    let page = launch_with_agents(&json!({}));
    let readiness = page.get_by_test_id("welcome-readiness");
    expect(&readiness).to_contain_text("Found");
    expect(&readiness).to_contain_text("Git 2.43.0");
    expect(&readiness).to_contain_text("Claude Code 2.1.72");
    expect(&page.get_by_test_id("welcome-setup-toggle")).to_have_text(pattern("Show setup", ""));
    expect(&page.get_by_test_id("welcome-git-status")).to_be_hidden();
    expect(&page.get_by_test_id("welcome-open-project")).to_be_enabled();
    // The button says it all, so there is no line below it.
    expect(&page.get_by_text(LOOK_AROUND)).to_have_count(0);

    // The version beside the name.
    let version = page.get_by_test_id("welcome-app-version");
    expect(&version).to_be_visible();
    expect(&version).to_have_text("v0.1.0");
}

/// Without an agent the button still works. Otherwise there would be no way into the app.
fn blocked() {
    let page =
        launch_with_agents(&json!({ "claude": { "found": false, "path": null, "version": null } }));
    expect(&page.get_by_text("Install one agent CLI to run tasks.")).to_be_visible();
    expect(&page.get_by_test_id("welcome-setup-toggle")).to_have_text(pattern("Hide setup", ""));
    expect(&page.get_by_test_id("welcome-git-status")).to_be_visible();
    expect(&page.get_by_test_id("welcome-open-project")).to_be_enabled();
    expect(&page.get_by_text(LOOK_AROUND)).to_be_visible();
}

/// A signed-out agent beside one that works is most likely one the user gave up, so nobody is asked to sign in.
fn signed_out_beside_ready() {
    let page = launch_with_agents(&json!({
        "opencode": {
            "found": true, "path": "/usr/bin/opencode", "version": "1.14.25", "authenticated": false,
        },
    }));
    let readiness = page.get_by_test_id("welcome-readiness");
    expect(&readiness).to_contain_text("Found");
    // It names the one that works, and does not count two.
    expect(&readiness).to_contain_text("Claude Code 2.1.72");
    expect(&page.get_by_text("Sign in to OpenCode to run tasks.")).to_have_count(0);
    expect(&page.get_by_test_id("welcome-setup-toggle")).to_have_text(pattern("Show setup", ""));
    expect(&page.get_by_text(LOOK_AROUND)).to_have_count(0);
}

fn signed_out() {
    let page = launch_with_agents(&json!({ "claude": { "authenticated": false } }));
    expect(&page.get_by_text("Sign in to Claude Code to run tasks.")).to_be_visible();
    expect(&page.get_by_test_id("welcome-setup-toggle")).to_have_text(pattern("Hide setup", ""));
    expect(&page.get_by_test_id("welcome-open-project")).to_be_enabled();
}

fn several_agents() {
    let page = launch_with_agents(
        &json!({ "codex": { "found": true, "path": "/usr/bin/codex", "version": "1.0.0" } }),
    );
    let readiness = page.get_by_test_id("welcome-readiness");
    expect(&readiness).to_contain_text("Git 2.43.0");
    expect(&readiness).to_contain_text("2 agents");
    expect(&readiness).not().to_contain_text("Claude Code");
}

fn mascot_waves_once() {
    let page = launch_with_agents(&json!({}));
    let mascot = mascot_of(&page);
    expect(&mascot).to_be_visible();
    expect_blink_loop(&mascot);
    // The blinking has no end, so this is where it stays.
    expect(&mascot)
        .not()
        .to_have_class(pattern("overseer--wave-once", ""));
    // The frames of both movements are there all the time.
    expect(&mascot.locator(".overseer-frame--rest")).to_have_count(1);
    expect(&mascot.locator(".overseer-frame--blink")).to_have_count(1);
    expect(&mascot.locator(".overseer-frame--wave")).to_have_count(1);
}

/// Every frame is invisible but the one it rests on. When that one is missing, the mascot is gone without its movement. The setting
/// and the wish of the system stop it in two ways, so each has a case.
fn mascot_without_animations() {
    let page = launch_on(&json!({}), None, NO_MOTION, None);
    let mascot = mascot_of(&page);
    expect(&mascot).to_be_visible();
    expect(&mascot.locator(".overseer-frame--rest")).to_be_visible();
    // A wave of no length still ends, so it does not stand still in the middle of one.
    expect_blink_loop(&mascot);
    expect(&mascot.locator(".overseer-frame--rest")).to_be_visible();
    assert_eq!(
        style_of_rest_frame(&mascot, "animationDuration"),
        "0s",
        "the class for no motion did nothing, so this looked at the usual movement"
    );
}

fn mascot_with_reduced_motion() {
    let media = Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    };
    let page = launch_on(&json!({}), None, "", Some(&media));
    let mascot = mascot_of(&page);
    expect(&mascot).to_be_visible();
    // Here nothing moves at all, so the wave never ends and the mascot rests from the start.
    expect(&mascot.locator(".overseer-frame--rest")).to_be_visible();
    // One that is not there is hidden too.
    expect(&mascot.locator(".overseer-frame--wave")).to_have_count(1);
    expect(&mascot.locator(".overseer-frame--wave")).to_be_hidden();
    assert_eq!(
        style_of_rest_frame(&mascot, "animationName"),
        "none",
        "the page does not know the wish of the system, so this looked at the usual movement"
    );
}

/// The accent of this theme is so light that white words on it cannot be read. It compares the color itself, so any light one fails.
fn ember_theme() {
    let page = launch_on(&json!({}), Some(&json!({ "theme": "ember" })), "", None);
    let button = page.get_by_test_id("welcome-open-project");
    expect(&button).to_be_enabled();
    let color = button.evaluate("(element) => getComputedStyle(element).color");
    assert_eq!(color, "rgb(31, 26, 23)");
}

/// The app needs git, and one of the agents. So git does not stand among them.
fn core_and_agents() {
    let page = launch_with_agents(&json!({}));
    page.get_by_test_id("welcome-setup-toggle").click();
    let panel = page.locator("#welcome-setup-panel");
    expect(&panel.get_by_text_exactly("Core")).to_be_visible();
    expect(&panel.get_by_text_exactly("Agents")).to_be_visible();
    expect(&page.get_by_test_id("welcome-git-status")).to_be_visible();
    let among_agents =
        page.locator(r#"[data-testid="welcome-agent-grid"] [data-testid="welcome-git-status"]"#);
    expect(&among_agents).to_have_count(0);
}

fn click_on_the_row() {
    let page = launch_with_agents(&json!({}));
    let panel = page.locator("#welcome-setup-panel");
    expect(&panel).to_be_hidden();
    // The words about git and the agents, and not "Show setup".
    page.get_by_test_id("welcome-readiness").click();
    expect(&panel).to_be_visible();
    page.get_by_test_id("welcome-readiness").click();
    expect(&panel).to_be_hidden();
}

fn click_on_the_toggle() {
    let page = launch_with_agents(&json!({}));
    let toggle = page.get_by_test_id("welcome-setup-toggle");
    let git = page.get_by_test_id("welcome-git-status");
    expect(&git).to_be_hidden();

    toggle.click();
    expect(&git).to_be_visible();
    expect(&toggle).to_have_text(pattern("Hide setup", ""));

    toggle.click();
    expect(&git).to_be_hidden();
    expect(&toggle).to_have_text(pattern("Show setup", ""));
}

fn footer_links() {
    let page = launch_with_agents(&json!({}));
    let guide = page.get_by_test_id("welcome-setup-guide");
    let phone = page.get_by_test_id("welcome-pair-phone");
    expect(&guide).to_be_visible();
    expect(&phone).to_be_visible();
    expect(&guide).to_have_text(pattern("Read the setup guide", ""));
    expect(&phone).to_have_text(pattern("Pair a phone", ""));

    // On one line, one after the other. A pixel is allowed for heights that differ by a fraction.
    let guide_box = present(guide.try_bounding_box(), "place of the guide's link");
    let phone_box = present(phone.try_bounding_box(), "place of the phone's link");
    assert!((phone_box.y - guide_box.y).abs() <= 1.0);
    assert!(phone_box.x > guide_box.right());

    // In this order, so that each address belongs to its own link.
    guide.click();
    phone.click();
    poll(|| page.evaluate("() => window.__openedExternalUrls ?? []")).to_be(json!([
        "https://kangentic.com/getting-started/",
        "https://kangentic.com/mobile/pairing/",
    ]));
}
