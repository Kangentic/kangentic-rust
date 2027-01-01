//! The Updates page, the one place where an update is found and installed, and which the app opens on after one. Without this a user is
//! told of an update twice or never, cannot restart into it, or finds the keyboard in no terminal when they leave the page.
//!
//! The mock runs version 0.1.0, so 0.2.0 is the update.
use serde_json::{Value, json};

use crate::app::{
    WINDOW, fill, launch_page, launch_seeded, mark_first_output, open_app_after, settle_frames,
};
use crate::board::{let_any_close_finish, open_also, toast_count_right_now};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[
    (
        "a ready update is told by a toast, and the Updates page shows each state and acts on it",
        from_the_toast,
    ),
    (
        "a newer ready version updates the one \"A new update\" toast in place, and opening the page takes it down",
        one_toast,
    ),
    (
        "the page closes for every other rail page, Escape yields to Settings, and a blocked install copies and links",
        beside_other_pages,
    ),
    (
        "a release list that fails to load says so and the page still shows its own notes",
        no_release_list,
    ),
    (
        "while the release list is on its way its place says so, and the page shows its own notes",
        slow_release_list,
    ),
    (
        "a build with no updater says updates are off, offers no check, and still lists the releases",
        no_updater,
    ),
    (
        "the first launch on a new version opens on the Updates page, and one Escape gives the project back",
        first_launch,
    ),
    (
        "the board waits for the launch check, and opening a task from the landing leaves the page",
        board_waits,
    ),
    (
        "the Command Terminal showing at quit comes back once the page is left, with the keyboard",
        command_terminal_comes_back,
    ),
    (
        "a version already seen, or one that could not be read, opens on the board",
        opens_on_the_board,
    ),
    (
        "leaving the landing with an update ready tells that version, so it does not toast, and the keyboard goes to the bottom panel",
        leaving_tells,
    ),
    (
        "an update still downloading is not told by leaving the landing, and every way off the page closes it",
        ways_off_the_page,
    ),
    (
        "leaving the landing for another page leaves the keyboard alone, and a board conversation window stands down under a page",
        to_another_page,
    ),
    (
        "a config that fails to load still finishes the launch check, on the board, with the version unmarked",
        no_config,
    ),
]);

const PULL_REQUEST: &str = "https://github.com/Kangentic/kangentic/pull/965";
const RELEASES: &str = "https://github.com/Kangentic/kangentic/releases";
const INSTALL: &str =
    "sudo apt install /home/dev/.cache/kangentic-updater/pending/kangentic_0.2.0_amd64.deb";
const NEW_UPDATE: &str = "A new update to Kangentic is available";

const PROJECT: &str = "proj-updates-landing";
const TASK: &str = "task-updates-landing";
const SESSION: &str = "sess-updates-landing";
const COMMAND_SESSION: &str = "sess-updates-landing-terminal";
const CONVERSATION: &str = "sess-landing-conversation";

/// The versions that the settings keep: the one the user was told of as an update, and the one they last left the page on.
const TOLD: &str = "lastSeenReleaseNotesVersion";
const LEFT_ON: &str = "lastWhatsNewShownVersion";

fn notes() -> String {
    let fixes: String = (1..=8)
        .map(|number| format!("- Fix number {number}.\n"))
        .collect();
    format!(
        "## Breaking changes\n- A source is removed.\n## Features\n- A new page. ([#965]({PULL_REQUEST}))\n\
         ## Fixes\n{fixes}## Other\n- Docs caught up."
    )
}

/// This version can be installed.
pub fn ready(version: &str) -> Value {
    json!({
        "phase": "ready",
        "version": version,
        "releaseNotes": notes(),
        "releaseDate": "2026-11-30T12:00:00Z",
        "passwordRequired": false,
        "supported": true,
    })
}

fn up_to_date() -> Value {
    json!({ "phase": "up-to-date", "passwordRequired": false, "supported": true })
}

fn release(version: &str, day: u32, body: &str) -> Value {
    let published = format!("2026-11-{day:02}T12:00:00Z");
    json!({ "version": version, "publishedAt": published, "body": body })
}

fn history(older: Vec<Value>) -> Value {
    let releases: Vec<Value> = std::iter::once(release("0.2.0", 30, &notes()))
        .chain(older)
        .collect();
    json!({ "ok": true, "releases": releases })
}

/// Three releases below the update. The first has the headings that releases had before.
fn older_releases() -> Vec<Value> {
    let old_headings = "## What's New\n- Older feature.\n## Bug Fixes\n- Older fix.";
    vec![
        release("0.1.1", 27, old_headings),
        release("0.1.0", 25, "## Features\n- Running version feature."),
        release("0.0.9", 22, "## Fixes\n- Ancient fix."),
    ]
}

#[track_caller]
fn launch_with(status: &Value, history: &Value) -> Page {
    launch_seeded(&format!(
        "window.__mockUpdateStatus = {status}; window.__mockReleaseHistory = {history};"
    ))
}

/// The core says this of the update.
#[track_caller]
pub fn say(page: &Page, status: &Value) {
    page.evaluate_with(
        "(status) => { window.__mockFireUpdateStatus(status); }",
        status,
    );
}

/// How often the page asked the core for this.
#[track_caller]
pub fn calls(page: &Page, name: &str) -> usize {
    page.read("(name) => (window[name] ?? []).length", name)
}

#[track_caller]
fn saved(page: &Page, key: &str) -> Value {
    page.evaluate_with(
        "async (key) => (await window.electronAPI.config.get())[key]",
        key,
    )
}

#[track_caller]
fn opened_links(page: &Page) -> Vec<String> {
    page.read("() => window.__openedExternalUrls ?? []", ())
}

/// The kinds of the parts of some release notes, or the versions of some rows.
#[track_caller]
fn all_of(elements: &Locator, attribute: &str) -> Value {
    let names = format!("(all) => all.map((one) => one.getAttribute('{attribute}'))");
    elements.evaluate_all(&names)
}

pub fn updates_page(page: &Page) -> Locator {
    page.get_by_test_id("updates-page")
}

fn earlier_release(page: &Page, version: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="earlier-release"][data-version="{version}"]"#
    ))
}

/// The mark on an earlier release that the user has not had yet.
fn new_mark(page: &Page, version: &str) -> Locator {
    earlier_release(page, version).get_by_test_id("earlier-release-new-chip")
}

/// The notice of an update. It stays until somebody closes it, so to wait until it is gone says something.
pub fn update_toast(page: &Page) -> Locator {
    page.get_by_test_id("toast").having_text(NEW_UPDATE)
}

/// Waits until what the page was just asked for is drawn, and no animation that has an end still runs.
#[track_caller]
pub fn settle(page: &Page) {
    settle_frames(page, 2);
    let running = || {
        page.evaluate(
            "() => document.getAnimations().filter((animation) => animation.playState === 'running'
              && animation.effect?.getComputedTiming().iterations !== Infinity).length",
        )
    };
    poll(running).to_be(0);
    settle_frames(page, 2);
}

fn from_the_toast() {
    set_timeout(60_000);
    let page = launch_with(&ready("0.2.0"), &history(older_releases()));

    let toast = update_toast(&page);
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("Version 0.2.0 is ready to install.");
    poll(|| saved(&page, TOLD)).to_be("0.2.0");
    page.get_by_test_id("update-available-button").click();
    expect(&updates_page(&page)).to_be_visible();
    expect(&toast).that_stays().to_have_count(0);

    shows_the_notes(&page);
    shows_earlier_releases(&page);
    acts_on_each_state(&page);

    page.press("Escape");
    expect(&updates_page(&page)).to_have_count(0);
}

#[track_caller]
fn shows_the_notes(page: &Page) {
    expect(&page.get_by_test_id("updates-status-pill")).to_have_attribute("data-phase", "ready");
    expect(&page.get_by_test_id("updates-version")).to_have_text("Kangentic 0.2.0");
    expect(&page.get_by_test_id("updates-meta")).to_have_text(pattern("^Released ", ""));
    expect(&page.get_by_test_id("updates-restart")).to_be_visible();
    expect(&page.get_by_test_id("updates-check")).to_have_count(0);

    let notes = page.get_by_test_id("updates-hero");
    let sections = notes.get_by_test_id("release-section");
    expect(&sections).to_have_count(4);
    let kinds = all_of(&sections, "data-section");
    assert_eq!(kinds, json!(["breaking", "features", "fixes", "other"]));
    // A long part shows five lines, and all of them when it is asked.
    let fixes = notes.locator(r#"[data-section="fixes"]"#);
    let more = fixes.get_by_test_id("release-section-show-more");
    expect(&fixes.get_by_test_id("release-section-count")).to_have_text("8");
    expect(&fixes.locator("li")).to_have_count(5);
    more.click();
    expect(&fixes.locator("li")).to_have_count(8);
    expect(&more).to_have_count(0);

    // A link must not take the window of the app along. A listener of the window is the last to hear of the click.
    page.evaluate(
        "() => {
          window.addEventListener('click', (event) => {
            document.body.dataset.clickDefaultPrevented = String(event.defaultPrevented);
          }, { once: true });
        }",
    );
    notes.get_by_role(&Role::named("link", "#965")).click();
    expect(&page.locator("body")).to_have_attribute("data-click-default-prevented", "true");
    poll(|| opened_links(page)).to_be([PULL_REQUEST]);
    notes.get_by_test_id("release-full-notes-link").click();
    let full_notes = format!("{RELEASES}/tag/v0.2.0");
    poll(|| opened_links(page)).to_be([PULL_REQUEST, &full_notes]);
}

#[track_caller]
fn shows_earlier_releases(page: &Page) {
    let rows = page.get_by_test_id("earlier-release");
    expect(&rows).to_have_count(3);
    let versions = all_of(&rows, "data-version");
    assert_eq!(versions, json!(["0.1.1", "0.1.0", "0.0.9"]));
    let row = earlier_release(page, "0.1.1");
    let sections = row.get_by_test_id("release-section");
    expect(&row).to_have_attribute("data-expanded", "false");
    expect(&new_mark(page, "0.1.1")).to_be_visible();
    expect(&new_mark(page, "0.1.0")).to_have_count(0);
    expect(&sections).to_have_count(0);
    row.get_by_test_id("earlier-release-toggle").click();
    expect(&row).to_have_attribute("data-expanded", "true");
    // Its old headings read as the new ones.
    let kinds = all_of(&sections, "data-section");
    assert_eq!(kinds, json!(["features", "fixes"]));
}

#[track_caller]
fn acts_on_each_state(page: &Page) {
    let restart = page.get_by_test_id("updates-restart");
    restart.click();
    poll(|| calls(page, "__mockInstallUpdateCalls")).to_be(1);

    let mut status = ready("0.2.0");
    status["phase"] = json!("waiting");
    status["waitingAgentCount"] = json!(2);
    say(page, &status);
    expect(&page.get_by_test_id("updates-meta"))
        .to_have_text("2 agents are still working. Kangentic restarts when they finish.");
    page.get_by_test_id("updates-cancel-restart").click();
    poll(|| calls(page, "__mockCancelInstallCalls")).to_be(1);

    let mut status = ready("0.2.0");
    status["passwordRequired"] = json!(true);
    say(page, &status);
    expect(&restart).to_have_accessible_description("Asks for your password");

    let reason = "No graphical password prompt, such as pkexec, is installed.";
    let mut status = ready("0.2.0");
    status["phase"] = json!("blocked");
    status["blocked"] = json!({ "message": reason, "installCommand": INSTALL });
    say(page, &status);
    expect(&page.get_by_test_id("updates-blocked-message")).to_have_text(reason);
    expect(&page.get_by_test_id("updates-install-command"))
        .to_have_text(pattern("^sudo apt install ", ""));
    expect(&page.get_by_test_id("updates-copy-command")).to_be_visible();
    expect(&restart).to_have_count(0);

    say(page, &up_to_date());
    expect(&page.get_by_test_id("updates-version")).to_have_text("Kangentic 0.1.0");
    page.get_by_test_id("updates-check").click();
    poll(|| calls(page, "__mockCheckForUpdateCalls")).until(|count| *count >= 1);

    let automatic = page.get_by_test_id("updates-auto-update-switch");
    expect(&automatic).to_have_attribute("aria-checked", "true");
    automatic.click();
    expect(&automatic).to_have_attribute("aria-checked", "false");
}

fn one_toast() {
    let page = launch_page();
    let toast = update_toast(&page);
    let body = toast.get_by_test_id("toast-body");
    say(&page, &ready("0.2.0"));
    expect(&toast).to_have_count(1);
    expect(&body).to_have_text("Version 0.2.0 is ready to install.");

    say(&page, &ready("0.2.1"));
    expect(&body).to_have_text("Version 0.2.1 is ready to install.");
    expect(&toast).to_have_count(1);

    // The same one again, and then a newer one. Once the notice has that, the page is long done with the repeat.
    say(&page, &ready("0.2.1"));
    say(&page, &ready("0.2.2"));
    expect(&body).to_have_text("Version 0.2.2 is ready to install.");
    expect(&toast).to_have_count(1);

    page.get_by_test_id("update-available-button").click();
    expect(&updates_page(&page)).to_be_visible();
    expect(&toast).that_stays().to_have_count(0);

    // One that comes while the page is open is on the screen already, so it counts as told.
    say(&page, &ready("0.3.0"));
    poll(|| saved(&page, TOLD)).to_be("0.3.0");
    page.press("Escape");
    expect(&updates_page(&page)).to_have_count(0);
    // A notice would come as the page closes, so it would be there once the board is drawn.
    settle(&page);
    expect(&toast).that_stays().to_have_count(0);
}

fn beside_other_pages() {
    set_timeout(60_000);
    let twelve = (1..=12).rev().map(|patch| {
        let version = format!("0.1.{patch}");
        release(&version, patch + 8, "## Fixes\n- An older fix.")
    });
    let page = launch_with(&ready("0.2.0"), &history(twelve.collect()));
    gives_way_to_pages(&page);
    gives_way_to_settings(&page);

    expect(&page.get_by_test_id("earlier-release")).to_have_count(10);
    // The other two are behind a link.
    page.get_by_test_id("older-releases-link").click();
    poll(|| opened_links(&page)).to_be([RELEASES]);

    shares_its_switch(&page);
    copies_and_links(&page);

    let reasons =
        || -> Vec<String> { page.read("() => window.__mockCheckForUpdateCalls ?? []", ()) };
    say(&page, &up_to_date());
    page.get_by_test_id("updates-check").click();
    poll(reasons).until(|reasons| reasons.iter().any(|reason| reason == "manual"));
    page.evaluate("() => { window.dispatchEvent(new Event('online')); }");
    poll(reasons).until(|reasons| reasons.iter().any(|reason| reason == "network"));
}

#[track_caller]
fn gives_way_to_pages(page: &Page) {
    let updates = updates_page(page);
    let update_item = page.get_by_test_id("update-available-button");
    for (item, other) in [
        ("announcements-button", "announcements-page"),
        ("usage-stats-button", "stats-page"),
        ("agent-monitor-button", "monitor-page"),
        ("knowledge-graph-button", "knowledge-graph-page"),
    ] {
        let item = page.get_by_test_id(item);
        let other = page.get_by_test_id(other);
        update_item.click();
        expect(&updates).to_be_visible();
        item.click();
        expect(&other).to_be_visible();
        expect(&updates).to_have_count(0);
        // A second click goes back to the board.
        item.click();
        expect(&other).to_have_count(0);
    }
    let news = page.get_by_test_id("announcements-page");
    page.get_by_test_id("announcements-button").click();
    expect(&news).to_be_visible();
    update_item.click();
    expect(&updates).to_be_visible();
    expect(&news).to_have_count(0);
}

#[track_caller]
fn gives_way_to_settings(page: &Page) {
    let updates = updates_page(page);
    let settings = page.get_by_test_id("settings-panel");
    page.get_by_test_id("settings-button").click();
    expect(&settings.first()).to_be_visible();
    page.press("Escape");
    expect(&settings).to_have_count(0);
    let_any_close_finish(page);
    expect(&updates).to_be_visible();
    page.press("Escape");
    expect(&updates).to_have_count(0);
    page.get_by_test_id("update-available-button").click();
    expect(&updates).to_be_visible();
}

/// The switch on the page and the one in the settings are one value.
#[track_caller]
fn shares_its_switch(page: &Page) {
    let on_the_page = page.get_by_test_id("updates-auto-update-switch");
    let in_settings = page.get_by_test_id("setting-row-autoUpdate");
    expect(&on_the_page).to_have_attribute("aria-checked", "true");
    on_the_page.click();
    expect(&on_the_page).to_have_attribute("aria-checked", "false");

    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-tab-behavior").click();
    expect(&in_settings).to_be_visible();
    expect(&in_settings).to_have_attribute("aria-checked", "false");
    in_settings.click();
    expect(&in_settings).to_have_attribute("aria-checked", "true");

    page.press("Escape");
    expect(&page.get_by_test_id("settings-panel")).to_have_count(0);
    let_any_close_finish(page);
    expect(&updates_page(page)).to_be_visible();
    expect(&on_the_page).to_have_attribute("aria-checked", "true");
}

/// An update that cannot be installed gives a command to run and a file to load.
#[track_caller]
fn copies_and_links(page: &Page) {
    let download = "https://example.invalid/releases/kangentic_0.2.0_amd64.deb";
    page.evaluate(
        "() => {
          Object.defineProperty(navigator, 'clipboard', {
            configurable: true, value: { writeText: async (text) => { window.__copiedText = text; } },
          });
        }",
    );
    let mut status = ready("0.2.0");
    status["phase"] = json!("blocked");
    status["blocked"] = json!({
        "message": "No graphical password prompt is installed.",
        "installCommand": INSTALL,
        "downloadUrl": download,
    });
    say(page, &status);
    page.get_by_test_id("updates-copy-command").click();
    poll(|| page.evaluate("() => window.__copiedText")).to_be(INSTALL);
    page.get_by_test_id("updates-download-link").click();
    poll(|| opened_links(page)).until(|links| links.iter().any(|link| link == download));
}

/// The notes of the update came with it, so they are there without the list of releases.
#[track_caller]
fn expect_own_notes(page: &Page) {
    expect(&page.get_by_test_id("updates-version")).to_have_text("Kangentic 0.2.0");
    let notes = page.get_by_test_id("updates-hero");
    expect(&notes.get_by_test_id("release-section")).to_have_count(4);
}

fn no_release_list() {
    let page = launch_with(&ready("0.2.0"), &json!({ "ok": false }));
    page.get_by_test_id("update-available-button").click();
    expect(&updates_page(&page)).to_be_visible();
    expect(&page.get_by_test_id("earlier-releases-error")).to_be_visible();
    expect(&page.get_by_test_id("earlier-release")).to_have_count(0);
    expect_own_notes(&page);
}

fn slow_release_list() {
    let status = ready("0.2.0");
    let page = launch_seeded(&format!(
        "window.__mockUpdateStatus = {status};
         window.electronAPI.updater.getReleaseHistory = () => new Promise(() => {{}});"
    ));
    page.get_by_test_id("update-available-button").click();
    expect(&page.get_by_test_id("earlier-releases-loading")).to_be_visible();
    expect(&page.get_by_test_id("earlier-releases-error")).to_have_count(0);
    expect_own_notes(&page);
}

fn no_updater() {
    let status = json!({ "phase": "idle", "passwordRequired": false, "supported": false });
    let page = launch_with(&status, &history(older_releases()));
    page.get_by_test_id("update-available-button").click();
    expect(&page.get_by_test_id("updates-status-pill")).to_have_text("Updates off in this build");
    expect(&page.get_by_test_id("updates-check")).to_have_count(0);
    expect(&page.get_by_test_id("earlier-release").first()).to_be_visible();
    expect(&page.get_by_test_id("earlier-releases-error")).to_have_count(0);
}

/// A start of the app on a board with one running task.
#[derive(Default)]
struct Landing {
    /// The version that the user last left the Updates page on.
    last_seen: &'static str,
    /// The window of the task was open when the app was closed.
    has_window: bool,
    /// The Command Terminal was open then.
    has_command_terminal: bool,
    /// Runs after the mock, for an answer of the core that fails or comes late.
    after: &'static str,
}

impl Landing {
    #[track_caller]
    fn open(&self) -> Page {
        let mut older = older_releases();
        older.push(release(
            "0.0.8",
            20,
            "## Fixes\n- The fix they already had.",
        ));
        let mut config = json!({ LEFT_ON: self.last_seen });
        if self.has_command_terminal {
            config["commandTerminalOpenProjectId"] = json!(PROJECT);
        }
        if self.has_window {
            let layout = json!({
                "version": 1,
                "windows": [{
                    "taskId": TASK,
                    "title": "Landing task",
                    "geometry": { "x": 0.1, "y": 0.1, "w": 0.6, "h": 0.6 },
                    "restoreGeometry": null,
                    "state": "floating",
                }],
                "tileTree": null,
                "tileTreeRect": { "x": 0, "y": 0, "w": 1, "h": 1 },
                "focusedTaskId": TASK,
            });
            config["workspaceByProject"] = json!({ PROJECT: layout });
        }
        // Right after a start the core has not looked for an update yet.
        let status = json!({ "phase": "idle", "passwordRequired": false, "supported": true });
        let before = format!(
            "window.__mockConfigOverrides = {config}; window.__mockUpdateStatus = {status};
             window.__mockReleaseHistory = {};",
            history(older)
        );
        let seed = fill(
            include_str!("seeds/updates_page.js"),
            &[("COMMAND_TERMINAL", &self.has_command_terminal.to_string())],
        );
        let how = Open {
            size: Some(WINDOW),
            ..Open::default()
        };
        let first_paint = include_str!("seeds/updates_page_first_paint.js");
        open_app_after(&how, &[&before, first_paint], &[&seed, self.after])
    }

    /// The same, once the Updates page is there.
    #[track_caller]
    fn open_on_updates(&self) -> Page {
        let page = self.open();
        expect(&updates_page(&page)).timeout(15_000).to_be_visible();
        page
    }
}

fn task_window(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// What has the keyboard when a terminal has it.
fn keys_of(place: &Locator) -> Locator {
    place.locator(".xterm-helper-textarea")
}

fn first_launch() {
    // The release that runs now and the one before it are both new to this user.
    let page = Landing {
        last_seen: "0.0.8",
        has_window: true,
        ..Landing::default()
    }
    .open_on_updates();
    let window = task_window(&page);
    let pill = page.get_by_test_id("updates-status-pill");
    expect(&page.get_by_test_id("updates-version")).to_have_text("Kangentic 0.1.0");
    expect(&pill).to_have_text("Updated");
    // The project comes back below the page.
    expect(&window).to_have_count(1);
    assert_eq!(
        page.evaluate("() => window.__paintedFirst"),
        json!({ "board": false, "taskWindow": false })
    );
    assert_eq!(toast_count_right_now(&page, ""), 0);
    assert_eq!(saved(&page, LEFT_ON), "0.0.8");

    expect(&new_mark(&page, "0.0.9")).to_be_visible();
    expect(&earlier_release(&page, "0.0.8")).to_be_visible();
    expect(&new_mark(&page, "0.0.8")).to_have_count(0);

    mark_first_output(&page, SESSION);
    expect(&keys_of(&window)).to_have_count(1);
    page.press("Escape");
    expect(&updates_page(&page)).to_have_count(0);
    expect(&window).to_be_visible();
    expect(&keys_of(&window)).to_be_focused();
    poll(|| saved(&page, LEFT_ON)).to_be("0.1.0");
    // Had the same key closed the window too, it would still be there for its animation.
    settle(&page);
    expect(&window).to_be_visible();

    page.get_by_test_id("status-bar-version-pill").click();
    expect(&updates_page(&page)).to_be_visible();
    expect(&new_mark(&page, "0.0.9")).to_be_visible();
}

fn board_waits() {
    let page = Landing {
        last_seen: "0.0.9",
        after: "window.electronAPI.app.getVersion = () => new Promise((resolve) => {
                  window.__releaseVersion = () => resolve('0.1.0');
                });",
        ..Landing::default()
    }
    .open();
    // The page has all that the board needs, and does not know its version yet.
    let tasks =
        || page.evaluate("() => window.__zustandStores?.board.getState().tasks.length ?? 0");
    poll(tasks).timeout(15_000).to_be(1);
    settle_frames(&page, 2);
    expect(&page.locator("[data-swimlane-name]")).to_have_count(0);
    page.evaluate("() => { window.__releaseVersion(); }");
    expect(&updates_page(&page)).to_be_visible();

    // A notice, a search and a link all open a task this way.
    open_also(&page, TASK);
    expect(&updates_page(&page)).to_have_count(0);
    expect(&task_window(&page)).to_be_visible();
    poll(|| saved(&page, LEFT_ON)).to_be("0.1.0");
}

fn command_terminal_comes_back() {
    let page = Landing {
        last_seen: "0.0.9",
        has_window: true,
        has_command_terminal: true,
        ..Landing::default()
    }
    .open_on_updates();
    let terminal = page.get_by_test_id("command-terminal-window");
    expect(&keys_of(&task_window(&page))).to_have_count(1);
    expect(&terminal).to_have_count(0);
    mark_first_output(&page, SESSION);
    mark_first_output(&page, COMMAND_SESSION);

    page.press("Escape");
    expect(&terminal).to_have_count(1);
    // It lies over the window of the task, whose terminal must not get the keys.
    expect(&keys_of(&terminal)).to_be_focused();
}

fn opens_on_the_board() {
    let fails =
        "window.electronAPI.app.getVersion = async () => { throw new Error('no version'); };";
    for (last_seen, after) in [("0.1.0", ""), ("0.0.9", fails)] {
        let page = Landing {
            last_seen,
            after,
            ..Landing::default()
        }
        .open();
        expect(&page.locator(r#"[data-swimlane-name="To Do"]"#))
            .timeout(15_000)
            .to_be_visible();
        expect(&updates_page(&page)).to_have_count(0);
        assert_eq!(saved(&page, LEFT_ON), last_seen);
    }
}

fn leaving_tells() {
    let page = Landing {
        last_seen: "0.0.9",
        ..Landing::default()
    }
    .open_on_updates();
    mark_first_output(&page, SESSION);
    let pill = page.get_by_test_id("updates-status-pill");
    let toast = update_toast(&page);
    expect(&pill).to_have_text("Updated");
    say(&page, &ready("0.2.0"));
    expect(&pill).to_have_text("Update ready");
    expect(&toast).that_stays().to_have_count(0);

    page.press("Escape");
    expect(&updates_page(&page)).to_have_count(0);
    poll(|| saved(&page, LEFT_ON)).to_be("0.1.0");
    poll(|| saved(&page, TOLD)).to_be("0.2.0");
    // A notice would come as the page closes, so it would be there once the board is drawn.
    settle(&page);
    expect(&toast).that_stays().to_have_count(0);

    // No window of a task is open, so the terminal at the bottom gets the keys.
    let keys = keys_of(&page.get_by_test_id("terminal-panel-container"));
    expect(&keys).to_have_count(1);
    poll(|| keys.evaluate("(element) => document.activeElement === element")).to_be(true);
}

fn ways_off_the_page() {
    set_timeout(60_000);
    let page = Landing {
        last_seen: "0.0.9",
        ..Landing::default()
    }
    .open_on_updates();
    let updates = updates_page(&page);
    let mut status = up_to_date();
    status["phase"] = json!("downloading");
    status["version"] = json!("0.2.0");
    say(&page, &status);

    // Something the search found that is no task.
    page.press("Control+Shift+F");
    page.get_by_test_id("search-palette-input").fill("auth");
    page.locator(r#"[data-result-kind="conversation"]"#).click();
    expect(&updates).to_have_count(0);
    expect(&page.get_by_test_id("conversation-window")).to_be_visible();
    poll(|| saved(&page, LEFT_ON)).to_be("0.1.0");
    let told = saved(&page, TOLD);
    assert!(told.is_null() || told == "", "it counts as told: {told}");

    // The user has not heard of the update, so its notice comes once it is there.
    say(&page, &ready("0.2.0"));
    let toast = update_toast(&page);
    expect(&toast).to_be_visible();
    page.get_by_test_id("update-available-button").click();
    expect(&updates).to_be_visible();

    // A notice of the system that names a project and no task.
    page.evaluate_with(
        "(project) => { window.__mockFireNotificationClicked(project); }",
        PROJECT,
    );
    expect(&updates).to_have_count(0);

    page.get_by_test_id("status-bar-version-pill").click();
    expect(&updates).to_be_visible();
    open_command_terminal(&page);
    expect(&updates).to_have_count(0);
    expect(&page.get_by_test_id("command-terminal-window").first()).to_be_visible();
}

fn to_another_page() {
    set_timeout(60_000);
    let page = Landing {
        last_seen: "0.0.9",
        has_window: true,
        ..Landing::default()
    }
    .open_on_updates();
    let updates = updates_page(&page);
    mark_first_output(&page, SESSION);
    expect(&keys_of(&task_window(&page))).to_have_count(1);

    let usage = page.get_by_test_id("usage-stats-button");
    let usage_page = page.get_by_test_id("stats-page");
    usage.click();
    expect(&usage_page).to_be_visible();
    expect(&updates).to_have_count(0);
    poll(|| saved(&page, LEFT_ON)).to_be("0.1.0");
    // A terminal would get the keys a frame after the page closes.
    settle_frames(&page, 2);
    let in_a_terminal = page.evaluate(
        "() => document.activeElement?.classList.contains('xterm-helper-textarea') ?? false",
    );
    assert_eq!(in_a_terminal, false);
    usage.click();
    expect(&usage_page).to_have_count(0);

    // The window of a conversation does not hear the key to close while a page lies over it.
    let conversation = page.get_by_test_id("conversation-window");
    page.evaluate_with(
        "(id) => { window.__zustandStores.session.getState().setConversationSessionId(id); }",
        CONVERSATION,
    );
    expect(&conversation).to_be_visible();
    page.get_by_test_id("status-bar-version-pill").click();
    expect(&updates).to_be_visible();
    page.press("Control+Shift+W");
    settle(&page);
    expect(&conversation).to_be_visible();
    page.press("Escape");
    expect(&updates).to_have_count(0);
    let_any_close_finish(&page);
    expect(&conversation).to_be_visible();
    page.press("Control+Shift+W");
    expect(&conversation).to_have_count(0);

    // One that belongs to the page on top does.
    page.get_by_test_id("knowledge-graph-button").click();
    expect(&page.get_by_test_id("knowledge-graph-page")).to_be_visible();
    page.evaluate_with(
        "(anchor) => {
          window.__zustandStores.knowledgeGraphWindows.getState().openWindow({ kind: 'conversation', anchor });
        }",
        CONVERSATION,
    );
    expect(&conversation).to_be_visible();
    page.press("Control+Shift+W");
    expect(&conversation).to_have_count(0);
}

fn no_config() {
    let page = Landing {
        last_seen: "0.0.9",
        // The app cannot read its settings, and the test still can.
        after: "(() => {
                  const { config } = window.electronAPI;
                  window.__readSavedConfig = config.get.bind(config);
                  config.get = async () => { throw new Error('no config'); };
                })();",
        ..Landing::default()
    }
    .open();
    expect(&page.locator(r#"[data-swimlane-name="To Do"]"#))
        .timeout(15_000)
        .to_be_visible();
    expect(&updates_page(&page)).to_have_count(0);
    let kept = page.evaluate_with(
        "async (key) => (await window.__readSavedConfig())[key]",
        LEFT_ON,
    );
    assert_eq!(kept, "0.0.9");
}
