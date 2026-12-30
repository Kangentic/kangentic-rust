//! The first screen with an agent that is not signed in. Beside a ready agent it says so quietly. Without one, signing in is the next
//! step, and a user who does not see that starts tasks that cannot run.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, open_app_after};
use crate::expect::expect;
use crate::locator::{Find, Locator, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::values::Soft;

pub const FILE: File = File::free(&[
    (
        "Agent Auth Warning - Welcome Screen, another agent ready > a signed-out Kimi is a quiet card behind the collapsed panel, with a Copy login link",
        quiet_card,
    ),
    (
        "Agent Auth Warning - Welcome Screen, another agent ready > clicking Copy login writes \"kimi login\" to the clipboard and flips to \"Copied!\"",
        copies_quietly,
    ),
    (
        "Agent Auth Warning - Welcome Screen, another agent ready > signed-out cards follow the ready ones in list order, one third wide, each on one line",
        quiet_cards_fit,
    ),
    (
        "Agent Auth Warning - Welcome Screen, another agent ready > a signed-out Claude Code beside a ready Codex does not block: the header names the ready agent",
        ready_agent_is_named,
    ),
    (
        "Agent Auth Warning - Welcome Screen, another agent ready > Kimi signed in shows its version and no sign-in line",
        signed_in,
    ),
    (
        "Agent Auth Warning - Welcome Screen, another agent ready > OpenCode with a null probe (it failed) is treated as signed in",
        failed_probe,
    ),
    (
        "Agent Auth Warning - Welcome Screen, another agent ready > OpenCode with no probe at all is treated as signed in",
        no_probe,
    ),
    (
        "Agent Auth Warning - Welcome Screen, no agent ready > a signed-out OpenCode as the only agent asks for sign-in with the attention mark",
        asks_for_sign_in,
    ),
    (
        "Agent Auth Warning - Welcome Screen, no agent ready > the sign-in row leads the grid and spans it, so its button and status stay on one line",
        sign_in_row_fits,
    ),
    (
        "Agent Auth Warning - Welcome Screen, no agent ready > clicking the Copy button writes \"opencode auth login\" to the clipboard and flips to \"Copied!\"",
        copies_the_command,
    ),
]);

/// The app with other answers for some agents. Claude Code is installed and signed in unless they say otherwise.
#[track_caller]
fn open(agents: &Value) -> Page {
    let how = Open {
        size: Some(WINDOW),
        permissions: &["clipboard-read", "clipboard-write"],
        ..Open::default()
    };
    let script = format!("window.__mockAgentListOverrides = {agents};");
    let page = open_app_after(&how, &[&script], &[]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

fn kimi(authenticated: bool) -> Value {
    json!({
        "found": true, "path": "/usr/bin/kimi", "version": "1.37.0", "authenticated": authenticated,
    })
}

fn signed_out_opencode() -> Value {
    json!({
        "found": true, "path": "/usr/bin/opencode", "version": "1.14.25", "authenticated": false,
    })
}

/// `OpenCode` is signed out, and no other agent is installed.
#[track_caller]
fn open_with_none_ready() -> Page {
    open(&json!({
        "claude": { "found": false, "path": null, "version": null },
        "opencode": signed_out_opencode(),
    }))
}

fn setup_toggle(page: &Page) -> Locator {
    page.get_by_test_id("welcome-setup-toggle")
}

#[track_caller]
fn expand_setup(page: &Page) {
    let toggle = setup_toggle(page);
    expect(&toggle).to_have_text(pattern("Show setup", ""));
    toggle.click();
    expect(&toggle).to_have_text(pattern("Hide setup", ""));
}

fn card(page: &Page, agent: &str) -> Locator {
    page.get_by_test_id(&format!("welcome-agent-{agent}"))
}

fn copy_login(page: &Page, agent: &str) -> Locator {
    page.get_by_test_id(&format!("welcome-agent-{agent}-copy-login"))
}

/// Clicks on the button, and looks that the clipboard has the command. Another case can have left the same one there, so something
/// else goes in first.
#[track_caller]
fn expect_copied(page: &Page, button: &Locator, command: &str) {
    page.evaluate("() => navigator.clipboard.writeText('nothing copied yet')");
    button.click();
    expect(button).to_contain_text("Copied!");
    let copied = page.evaluate("() => navigator.clipboard.readText()");
    assert_eq!(copied, command);
}

/// Where the parts of the grid are, with `OpenCode` signed out.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Geometry {
    first_three: Vec<Option<String>>,
    signed_out_width: f64,
    signed_out_right: f64,
    sibling_width: f64,
    line_height: f64,
    status_height: f64,
    copy_height: f64,
    copy_right: f64,
}

/// The status line of a card has a fixed height, which hides that a text takes two lines. So the parts are held against a text of
/// the Claude Code card that has one line. The answer is `null` when a part is missing.
#[track_caller]
fn measure(page: &Page, one_line: &str) -> Value {
    page.evaluate_with(
        r#"(oneLine) => {
          const find = (id) => document.querySelector(`[data-testid="${id}"]`);
          const textIn = (card, text) => [...card.querySelectorAll('span')].find((span) => span.textContent === text);
          const grid = find('welcome-agent-grid');
          const signedOut = find('welcome-agent-opencode');
          const sibling = find('welcome-agent-claude');
          const copy = find('welcome-agent-opencode-copy-login');
          if (!grid || !signedOut || !sibling || !copy) return null;
          const status = textIn(signedOut, 'Not signed in');
          const line = textIn(sibling, oneLine);
          if (!status || !line) return null;
          return {
            firstThree: [...grid.children].slice(0, 3).map((child) => child.getAttribute('data-testid')),
            signedOutWidth: signedOut.getBoundingClientRect().width,
            signedOutRight: signedOut.getBoundingClientRect().right,
            siblingWidth: sibling.getBoundingClientRect().width,
            lineHeight: line.getBoundingClientRect().height,
            statusHeight: status.getBoundingClientRect().height,
            copyHeight: copy.getBoundingClientRect().height,
            copyRight: copy.getBoundingClientRect().right,
          };
        }"#,
        one_line,
    )
}

fn quiet_card() {
    let page = open(&json!({ "kimi": kimi(false) }));
    expect(&page.get_by_test_id("welcome-readiness")).to_contain_text("Found");
    expand_setup(&page);

    let kimi = card(&page, "kimi");
    expect(&kimi).to_be_visible();
    expect(&kimi.get_by_text("Not signed in")).to_be_visible();
    expect(&kimi.locator(".text-attention")).to_have_count(0);

    let copy = copy_login(&page, "kimi");
    expect(&copy).to_have_text("Copy login");
    // The command is not on the screen, so the name of the button has it.
    expect(&copy).to_have_accessible_name(pattern("kimi login", ""));
    // The tip says it to whoever has a mouse, and the description to all others.
    copy.hover();
    expect(&page.locator("[data-tooltip]")).to_have_text("kimi login");
    expect(&copy).to_have_accessible_description("kimi login");

    // It does not look ready: no check, and a muted name.
    let check = "svg.lucide-circle-check-big";
    let name = "div.text-sm.font-medium";
    let muted = || pattern("text-fg-muted", "");
    let claude = card(&page, "claude");
    expect(&claude.locator(check)).to_have_count(1);
    expect(&kimi.locator(check)).to_have_count(0);
    expect(&kimi.locator(name)).to_have_class(muted());
    expect(&claude.locator(name)).not().to_have_class(muted());
}

fn copies_quietly() {
    let page = open(&json!({ "kimi": kimi(false) }));
    expand_setup(&page);
    expect_copied(&page, &copy_login(&page, "kimi"), "kimi login");
}

fn quiet_cards_fit() {
    let page = open(&json!({ "kimi": kimi(false), "opencode": signed_out_opencode() }));
    expand_setup(&page);
    expect(&copy_login(&page, "opencode")).to_be_visible();

    let seen = measure(&page, "v2.1.72");
    assert!(!seen.is_null(), "a part of the grid is missing");
    let seen: Geometry = serde_json::from_value(seen).expect("a number for each part");
    assert_eq!(
        seen.first_three,
        [
            "welcome-agent-claude",
            "welcome-agent-kimi",
            "welcome-agent-opencode"
        ]
        .map(|id| Some(id.to_owned()))
    );
    let mut soft = Soft::default();
    soft.check(|| {
        assert!(
            seen.signed_out_width < seen.sibling_width * 1.5,
            "the signed-out card spans more than its third: {} against {}",
            seen.signed_out_width,
            seen.sibling_width
        );
    });
    soft.check(|| {
        assert!(
            seen.status_height < seen.line_height * 1.5,
            "Not signed in wraps: {} against {}",
            seen.status_height,
            seen.line_height
        );
    });
    soft.check(|| {
        assert!(
            seen.copy_height < seen.line_height * 1.5,
            "the Copy login link wraps: {} against {}",
            seen.copy_height,
            seen.line_height
        );
    });
    soft.check(|| {
        assert!(
            seen.copy_right <= seen.signed_out_right,
            "the Copy login link overflows the card: {} against {}",
            seen.copy_right,
            seen.signed_out_right
        );
    });
    soft.end();
}

fn ready_agent_is_named() {
    let page = open(&json!({
        "claude": { "authenticated": false },
        "codex": { "found": true, "path": "/usr/bin/codex", "version": "1.0.0" },
    }));
    // Only ready agents count here. So the one that is ready has its name there, though another one comes first in the list.
    let readiness = page.get_by_test_id("welcome-readiness");
    expect(&readiness).to_contain_text("Codex CLI 1.0.0");
    expect(&readiness).not().to_contain_text("Claude Code");
    expect(&page.get_by_text("Sign in to Claude Code")).to_have_count(0);
    expect(&setup_toggle(&page)).to_have_text(pattern("Show setup", ""));
}

fn signed_in() {
    let page = open(&json!({ "kimi": kimi(true) }));
    expand_setup(&page);
    let kimi = card(&page, "kimi");
    expect(&kimi.get_by_text("v1.37.0")).to_be_visible();
    expect(&kimi.get_by_text("Not signed in")).to_have_count(0);
    expect(&kimi.locator(".text-attention")).to_have_count(0);
}

/// Somebody looked and could not tell, such as when a file cannot be read.
fn failed_probe() {
    expect_taken_for_signed_in(&json!({
        "found": true, "path": "/usr/bin/opencode", "version": "1.14.25", "authenticated": null,
    }));
}

/// Nobody looks at all, so the answer has no such key.
fn no_probe() {
    expect_taken_for_signed_in(&json!({
        "found": true, "path": "/usr/bin/opencode", "version": "1.14.25",
    }));
}

#[track_caller]
fn expect_taken_for_signed_in(opencode: &Value) {
    let page = open(&json!({ "opencode": opencode }));
    expand_setup(&page);
    let card = card(&page, "opencode");
    expect(&card.get_by_text("v1.14.25")).to_be_visible();
    expect(&card.get_by_text("Not signed in")).to_have_count(0);
}

fn asks_for_sign_in() {
    let page = open_with_none_ready();
    expect(&page.get_by_text("Sign in to OpenCode to run tasks.")).to_be_visible();
    expect(&setup_toggle(&page)).to_have_text(pattern("Hide setup", ""));
    let card = card(&page, "opencode");
    expect(&card.get_by_text("Not signed in")).to_be_visible();
    expect(&card.locator(".text-attention")).to_have_count(1);
    expect(&copy_login(&page, "opencode")).to_contain_text("opencode auth login");
}

fn sign_in_row_fits() {
    let page = open_with_none_ready();
    expect(&copy_login(&page, "opencode")).to_be_visible();

    let seen = measure(&page, "Not installed");
    assert!(!seen.is_null(), "a part of the grid is missing");
    let seen: Geometry = serde_json::from_value(seen).expect("a number for each part");
    let mut soft = Soft::default();
    soft.check(|| {
        let first = seen.first_three.first().and_then(Option::as_deref);
        assert_eq!(
            first,
            Some("welcome-agent-opencode"),
            "the card does not lead the grid"
        );
    });
    soft.check(|| {
        assert!(
            seen.signed_out_width > seen.sibling_width * 2.0,
            "the card does not span the grid: {} against {}",
            seen.signed_out_width,
            seen.sibling_width
        );
    });
    soft.check(|| {
        assert!(
            seen.status_height < seen.line_height * 1.5,
            "Not signed in wraps: {} against {}",
            seen.status_height,
            seen.line_height
        );
    });
    soft.check(|| {
        assert!(
            seen.copy_right <= seen.signed_out_right,
            "the Copy button overflows the card: {} against {}",
            seen.copy_right,
            seen.signed_out_right
        );
    });
    soft.end();
}

fn copies_the_command() {
    let page = open_with_none_ready();
    expect_copied(&page, &copy_login(&page, "opencode"), "opencode auth login");
}
