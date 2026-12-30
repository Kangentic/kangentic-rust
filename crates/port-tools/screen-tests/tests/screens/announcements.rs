//! Without these a user misses news from the makers of the app: the badge on News is all that tells of it. Or it is counted for ever,
//! because the page beside the rail does not mark as read what it shows.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::{create_project, fill, launch_page, launch_seeded, open_settings, run_id};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "Announcements page, opened from News > a pushed announcement shows only as the News badge, with nothing drawn above the toolbar",
        only_a_badge,
    ),
    (
        "Announcements page, opened from News > News opens the page on that announcement with markdown, sections, per-link QR, and recorded external link",
        written_out,
    ),
    (
        "Announcements page, opened from News > an open page survives the feed dropping its announcement",
        withdrawn_while_open,
    ),
    (
        "Announcements page and the News item > News badges unread entries, the latest reads when the page shows it, and an Earlier card reads when opened",
        reads_what_it_shows,
    ),
    (
        "Announcements page and the News item > an announcement that arrives while the page is open is read, and Escape with Settings over the page closes only Settings",
        arrives_while_open,
    ),
    (
        "Announcements page and the News item > News toggles the page closed on a second press",
        second_press,
    ),
    (
        "Announcements page and the News item > the page lists announcements that are no longer active",
        no_longer_active,
    ),
    (
        "Announcements page and the News item > opening the page sends the read to main even when the local copy already has it",
        sends_the_read,
    ),
    (
        "Announcements page and the News item > the badge stays inside the rail and never clips a 2-digit count",
        two_digits,
    ),
    (
        "Announcements page and the News item > the Developer tab seed button fills every announcement surface at once",
        developer_button,
    ),
    (
        "Announcements page and the News item > the page shows an empty state when nothing has ever been archived",
        empty,
    ),
    (
        "Announcements mount-time pull > News badges an archive that was already recorded before the renderer mounted, with no push",
        there_at_the_start,
    ),
]);

/// What the core keeps of an announcement. The page writes the times, because it has a date of its own.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry<'a> {
    announcement: &'a Value,
    is_read: bool,
}

fn unread(announcement: &Value) -> Entry<'_> {
    Entry {
        announcement,
        is_read: false,
    }
}

fn already_read(announcement: &Value) -> Entry<'_> {
    Entry {
        announcement,
        is_read: true,
    }
}

fn announcement(id: &str, title: &str) -> Value {
    json!({ "id": id, "title": title, "body": format!("Body for {id}"), "links": [] })
}

fn untitled(id: &str) -> Value {
    announcement(id, &format!("Title for {id}"))
}

#[track_caller]
fn project_page() -> Page {
    let page = launch_page();
    create_project(&page, &format!("Announcements Test {}", run_id()));
    page
}

/// Sends the page these active announcements. Without an archive the mock makes one with an unread entry for each, as the core does
/// when it has just asked for news. Each push replaces the whole archive, so no case counts what another one left.
#[track_caller]
fn fire(page: &Page, active: &[Value], archive: Option<&[Entry]>) {
    // A push that comes before the page listens is lost.
    let listeners = || {
        page.read::<usize>(
            "() => window.__mockAnnouncementsChangedListeners.length",
            (),
        )
    };
    poll(listeners).until(|count| *count > 0);
    page.evaluate_with(
        "({ active, archive }) => {
          const now = new Date().toISOString();
          const history = archive?.map(({ announcement, isRead }) => (
            { announcement, firstSeenAt: now, readAt: isRead ? now : null }
          ));
          window.__mockFireAnnouncementsChanged(active, history);
        }",
        json!({ "active": active, "archive": archive }),
    );
}

/// Leaves nothing unread for the next case.
#[track_caller]
fn clear(page: &Page) {
    fire(page, &[], None);
}

fn announcements_page(page: &Page) -> Locator {
    page.get_by_test_id("announcements-page")
}

fn news(page: &Page) -> Locator {
    page.get_by_test_id("announcements-button")
}

fn badge(page: &Page) -> Locator {
    page.get_by_test_id("announcements-unread-badge")
}

fn cards(page: &Page) -> Locator {
    page.get_by_test_id("announcement-card")
}

fn latest(page: &Page) -> Locator {
    page.get_by_test_id("announcement-latest")
}

/// Closes the page through Projects on the rail, when it is open.
#[track_caller]
fn close_page(page: &Page) {
    if announcements_page(page).count() > 0 {
        page.get_by_test_id("app-rail-projects").click();
    }
    expect(&announcements_page(page)).to_have_count(0);
}

#[track_caller]
fn close_settings(page: &Page) {
    page.press("Escape");
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(3_000);
}

/// Forgets which announcements the page has told the core to mark as read.
#[track_caller]
fn forget_reads(page: &Page) {
    page.evaluate("() => { window.__mockAnnouncementMarkReadCalls = []; }");
}

#[track_caller]
fn sent_reads(page: &Page) -> Vec<String> {
    page.read("() => window.__mockAnnouncementMarkReadCalls", ())
}

fn only_a_badge() {
    let page = shared(project_page);
    let only = untitled(&format!("badge-only-{}", run_id()));
    fire(&page, &[only], None);
    expect(&badge(&page)).to_contain_text("1");

    // The toolbar begins right under the title bar, on one line with the header of the projects. So no strip is above it.
    let gap: Option<f64> = page.read(
        r#"() => {
          const header = document.querySelector('[data-testid="project-sidebar-header"]');
          const toolbar = document.querySelector('[data-testid="view-toggle"]');
          if (!header || !toolbar) return null;
          return Math.abs(header.getBoundingClientRect().top - toolbar.getBoundingClientRect().top);
        }"#,
        (),
    );
    assert!(gap.is_some(), "the header or the toolbar is not there");
    assert!(
        gap.is_some_and(|gap| gap <= 1.0),
        "they are {gap:?} pixels apart"
    );

    clear(&page);
    expect(&badge(&page)).to_have_count(0);
}

fn written_out() {
    let page = shared(project_page);
    let id = format!("page-{}", run_id());
    let tester_url = "https://play.google.com/apps/testing/com.kangentic.mobile";
    let status = json!({
        "id": id,
        "title": "Kangentic Mobile status",
        "body": "Status of **both platforms** below.",
        "sections": [
            { "heading": "iOS: in App Store review", "body": "Nothing to do yet." },
            {
                "heading": "Android: closed testing",
                "body": "Two steps to join.",
                "links": [{ "label": "Become a tester", "url": tester_url, "qr": true }],
            },
        ],
        "links": [{ "label": "Read the blog post", "url": "https://kangentic.com/blog/" }],
    });
    fire(&page, &[status], None);

    news(&page).click();
    expect(&announcements_page(&page)).to_be_visible();
    // The only one is the latest, which is the one that is written out.
    let latest = latest(&page);
    expect(&latest).to_have_attribute("data-announcement-id", &id);
    expect(&latest).to_contain_text("Kangentic Mobile status");
    expect(&latest.locator("strong").having_text("both platforms")).to_be_visible();

    let sections = latest.get_by_test_id("announcement-section");
    expect(&sections).to_have_count(2);
    expect(&sections.nth(0)).to_contain_text("iOS: in App Store review");
    expect(&sections.nth(1)).to_contain_text("Android: closed testing");

    // Only a link that asks for it has a QR code.
    let codes = latest.get_by_test_id("announcement-qr");
    expect(&codes).to_have_count(1);
    expect(&codes).to_have_attribute("src", pattern("^data:", ""));
    expect(&latest.get_by_test_id("announcement-link")).to_have_count(2);

    page.evaluate("() => { window.__openedExternalUrls = []; }");
    sections.nth(1).get_by_test_id("announcement-link").click();
    poll(|| page.evaluate("() => window.__openedExternalUrls")).to_be(json!([tester_url]));

    close_page(&page);
    clear(&page);
}

/// The archive keeps an announcement that is no longer in the news, and the page shows the archive.
fn withdrawn_while_open() {
    let page = shared(project_page);
    let withdrawn = announcement(
        &format!("page-retract-{}", run_id()),
        "Withdrawn while open",
    );
    fire(&page, std::slice::from_ref(&withdrawn), None);
    news(&page).click();
    expect(&announcements_page(&page)).to_be_visible();

    fire(&page, &[], Some(&[already_read(&withdrawn)]));
    expect(&announcements_page(&page)).to_be_visible();
    expect(&latest(&page)).to_contain_text("Withdrawn while open");

    close_page(&page);
    clear(&page);
}

fn reads_what_it_shows() {
    let page = shared(project_page);
    let run = run_id();
    let latest_id = format!("news-latest-{run}");
    let active = [
        announcement(&latest_id, "The latest one"),
        announcement(&format!("news-earlier-unread-{run}"), "Earlier unread"),
        announcement(&format!("news-earlier-read-{run}"), "Earlier read"),
    ];
    let archive = [
        unread(&active[0]),
        unread(&active[1]),
        already_read(&active[2]),
    ];
    fire(&page, &active, Some(&archive));
    expect(&news(&page)).to_be_visible();
    expect(&news(&page)).to_have_attribute("data-active", "false");
    expect(&badge(&page)).to_contain_text("2");

    // The latest is written out, so the page reads it as it opens.
    news(&page).click();
    expect(&announcements_page(&page)).to_be_visible();
    expect(&news(&page)).to_have_attribute("data-active", "true");
    expect(&latest(&page)).to_have_attribute("data-announcement-id", &latest_id);
    expect(&badge(&page)).to_contain_text("1");
    expect(&cards(&page)).to_have_count(2);
    let card = cards(&page).nth(0);
    let read_card = cards(&page).nth(1);
    expect(&card).to_have_attribute("data-unread", "true");
    expect(&read_card).to_have_attribute("data-unread", "false");
    expect(&read_card.get_by_test_id("announcement-read-mark")).to_be_visible();
    expect(&card.get_by_test_id("announcement-new-chip")).to_be_visible();

    // An earlier one opens where it is, and is read then.
    expect(&card).to_have_attribute("data-expanded", "false");
    let closed = card.bounding_box().width;
    let toggle = card.get_by_test_id("announcement-card-toggle");
    toggle.click();
    expect(&card).to_have_attribute("data-expanded", "true");
    expect(&toggle).to_have_attribute("aria-expanded", "true");
    expect(&card).to_have_attribute("data-unread", "false");
    // With nothing unread there is no badge, and not one that says 0.
    expect(&badge(&page)).to_have_count(0);

    // It is as wide as the grid, which has two columns. The gap between them and parts of a pixel need some room.
    let grid = page
        .get_by_test_id("announcements-earlier")
        .bounding_box()
        .width;
    let opened = card.bounding_box().width;
    assert!(
        opened > closed * 1.5,
        "it went from {closed} to {opened} pixels"
    );
    assert!(
        (opened - grid).abs() <= 2.0,
        "it has {opened} pixels in a grid of {grid}"
    );
    toggle.click();
    expect(&card).to_have_attribute("data-expanded", "false");

    page.press("Escape");
    expect(&announcements_page(&page)).to_have_count(0);
    expect(&news(&page)).to_have_attribute("data-active", "false");
    clear(&page);
}

fn arrives_while_open() {
    let page = shared(project_page);
    let run = run_id();
    let first_id = format!("live-first-{run}");
    let arriving_id = format!("live-arriving-{run}");
    let first = announcement(&first_id, "Already there");
    let arriving = announcement(&arriving_id, "Arrives while open");
    fire(&page, &[], Some(&[unread(&first)]));

    news(&page).click();
    expect(&latest(&page)).to_have_attribute("data-announcement-id", &first_id);
    expect(&badge(&page)).to_have_count(0);

    forget_reads(&page);
    fire(
        &page,
        std::slice::from_ref(&arriving),
        Some(&[unread(&arriving), already_read(&first)]),
    );
    expect(&latest(&page)).to_have_attribute("data-announcement-id", &arriving_id);
    poll(|| sent_reads(&page)).to_be(vec![arriving_id]);
    // The page shows it, so News does not count it.
    expect(&badge(&page)).to_have_count(0);

    open_settings(&page);
    close_settings(&page);
    // The page would close in the same key press and without an animation. So by now a wrong one is gone.
    expect(&announcements_page(&page)).to_be_visible();
    // Without Settings, Escape is for the page again.
    page.press("Escape");
    expect(&announcements_page(&page)).to_have_count(0);
    clear(&page);
}

fn second_press() {
    let page = shared(project_page);
    let only = untitled(&format!("toggle-{}", run_id()));
    fire(&page, &[], Some(&[already_read(&only)]));
    news(&page).click();
    expect(&announcements_page(&page)).to_be_visible();
    // The page begins beside the rail, so News is still under the mouse.
    news(&page).click();
    expect(&announcements_page(&page)).to_have_count(0);
    clear(&page);
}

/// An archive and nothing active: so it is after a start until the first answer comes, and when an announcement was taken back.
fn no_longer_active() {
    let page = shared(project_page);
    let run = run_id();
    let retired = announcement(&format!("history-retired-{run}"), "Retired announcement");
    let older = announcement(
        &format!("history-older-{run}"),
        "Older retired announcement",
    );
    fire(
        &page,
        &[],
        Some(&[already_read(&retired), already_read(&older)]),
    );

    news(&page).click();
    expect(&latest(&page)).to_contain_text("Retired announcement");
    expect(&cards(&page)).to_have_count(1);
    expect(&cards(&page).first()).to_contain_text("Older retired announcement");
    expect(&cards(&page).first()).to_have_attribute("data-unread", "false");
    close_page(&page);
    clear(&page);
}

/// The page has only a copy of the core's archive, and the two can differ. A read that the page kept to itself would be lost.
fn sends_the_read() {
    let page = shared(project_page);
    let id = format!("read-ahead-of-main-{}", run_id());
    let known = untitled(&id);
    fire(
        &page,
        std::slice::from_ref(&known),
        Some(&[already_read(&known)]),
    );
    expect(&badge(&page)).to_have_count(0);
    forget_reads(&page);

    news(&page).click();
    expect(&latest(&page)).to_have_attribute("data-announcement-id", &id);
    // Once or more. A second one changes nothing in the core.
    poll(|| sent_reads(&page)).until(|sent| sent.contains(&id));
    close_page(&page);
    clear(&page);
}

#[derive(Debug, Deserialize)]
struct Edges {
    left: f64,
    right: f64,
    top: f64,
    height: f64,
}

#[derive(Debug, Deserialize)]
struct Badge {
    rail: Option<Edges>,
    badge: Option<Edges>,
    clipped: bool,
}

/// The badge lies on the corner of the icon. It has to grow with its number, and not out of the rail onto the board.
fn two_digits() {
    let page = shared(project_page);
    let run = run_id();
    let all: Vec<Value> = (0..12)
        .map(|place| untitled(&format!("badge-geometry-{run}-{place}")))
        .collect();
    let archive: Vec<Entry> = all.iter().map(unread).collect();
    fire(&page, &[], Some(&archive));
    expect(&badge(&page)).to_contain_text("12");

    let seen: Badge = page.read(
        r#"() => {
          const rail = document.querySelector('[data-testid="app-rail"]');
          const badge = document.querySelector('[data-testid="announcements-unread-badge"]');
          const digits = badge?.querySelector('span');
          return {
            rail: rail ? rail.getBoundingClientRect().toJSON() : null,
            badge: badge ? badge.getBoundingClientRect().toJSON() : null,
            clipped: digits ? digits.scrollWidth > digits.clientWidth + 1 : true,
          };
        }"#,
        (),
    );
    let (Some(rail), Some(badge)) = (&seen.rail, &seen.badge) else {
        panic!("one of them is not there: {seen:?}");
    };
    assert!(!seen.clipped, "the digits do not fit: {seen:?}");
    assert!(badge.left >= rail.left, "{seen:?}");
    // Parts of a pixel differ from computer to computer.
    assert!(badge.right <= rail.right + 1.0, "{seen:?}");
    assert!(badge.top >= 0.0, "{seen:?}");
    assert!(badge.height <= 16.0, "{seen:?}");
    clear(&page);
}

/// Only a development build has this button.
fn developer_button() {
    let page = shared(project_page);
    fire(&page, &[], Some(&[]));
    expect(&badge(&page)).to_have_count(0);

    open_settings(&page);
    page.get_by_role(&Role::exactly("button", "Developer"))
        .click();
    page.get_by_test_id("dev-trigger-announcements-feed")
        .click();
    close_settings(&page);
    expect(&badge(&page)).to_contain_text("2");

    // The third one is no longer active, so it is only in the archive.
    news(&page).click();
    expect(&latest(&page)).to_contain_text("Kangentic Mobile is live on iOS and Android");
    expect(&cards(&page)).to_have_count(2);
    expect(&cards(&page).nth(1)).to_contain_text("Command Terminal");
    expect(&cards(&page).nth(1)).to_have_attribute("data-unread", "false");
    expect(&cards(&page).nth(0)).to_have_attribute("data-unread", "true");
    close_page(&page);
    clear(&page);
}

fn empty() {
    let page = shared(project_page);
    fire(&page, &[], Some(&[]));
    news(&page).click();
    expect(&page.get_by_test_id("announcements-empty")).to_be_visible();
    expect(&latest(&page)).to_have_count(0);
    expect(&cards(&page)).to_have_count(0);
    expect(&badge(&page)).to_have_count(0);
    close_page(&page);
}

/// Without a network no push ever comes, and the badge still has to be right. This one has a page of its own, with an archive that
/// was there first.
fn there_at_the_start() {
    let run = run_id();
    let [first, second, third] =
        [1, 2, 3].map(|place| untitled(&format!("mount-pull-history-{place}-{run}")));
    let archive = json!([unread(&first), unread(&second), already_read(&third)]);
    let seed = fill(
        include_str!("seeds/announcements.js"),
        &[("HISTORY", &archive.to_string())],
    );
    let page = launch_seeded(&seed);
    expect(&news(&page)).to_be_visible();
    expect(&badge(&page)).to_contain_text("2");
}
