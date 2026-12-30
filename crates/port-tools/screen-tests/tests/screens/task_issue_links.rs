//! The issues that are linked to a task, on its card, in its form and in its window. Without these tests the links of a card could wander
//! or lie on each other, a switch could hide the wrong kind, a look-up could eat what was typed, or a save could send nothing.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, open_app, open_settings};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Issues on a board card > with all three, issue and artifact share a 22px row and the PR takes the next, 6px apart; the issue pill shows its tracker and title",
        all_three_kinds,
    ),
    (
        "Issues on a board card > a click on the issue pill opens the issue, not the task",
        click_opens_the_issue,
    ),
    (
        "Issues on a board card > two issues show one stacked pill with no count, and a click opens a menu of two rows",
        two_issues,
    ),
    (
        "Issues on a board card > a menu of many issues stays inside a low window and scrolls to its last row",
        many_issues_in_a_low_window,
    ),
    (
        "Issues on a board card > a task with no issues draws no issue pill, and a card with no links draws no row",
        nothing_to_show,
    ),
    (
        "Cards switches for links > each switch hides its own kind, and the row is gone when all three are off",
        switches,
    ),
    (
        "Editing issues > Link issue refuses text and keeps it, adds a resolved issue, removes one, and Save sends issueLinkChanges",
        editing,
    ),
    (
        "Editing issues > a Bitbucket pull request links as a row, and the task own one is refused in any casing (#1369)",
        bitbucket,
    ),
    (
        "Editing issues > Save pressed while a lookup is still out waits for it and sends the issue it found",
        save_waits_for_the_lookup,
    ),
    (
        "Editing issues > an unsaved issue edit that is taken back sends no issueLinkChanges",
        edit_taken_back,
    ),
    (
        "Issues in the task window > the header button and the actions menu offer Link issue... then Open issue #n, and Open issue opens it",
        window_of_one_issue,
    ),
    (
        "Issues in the task window > with several issues the actions menu holds an Issues flyout of rows",
        window_of_several_issues,
    ),
]);

const ARTIFACT: &str = "https://www.figma.com/design/AbC123xyz/My-File";
const OWN_PULL_REQUEST: &str = "That is this task's own pull request. It is on the card already.";

fn issue_url(number: u32) -> String {
    format!("https://github.com/acme/web/issues/{number}")
}

fn issue_titled(number: u32, title: Option<&str>) -> Value {
    json!({
        "url": issue_url(number), "tracker": "github", "issue_id": number.to_string(),
        "display_id": format!("#{number}"), "repository": "acme/web", "title": title,
    })
}

/// An issue whose title nobody has looked up yet.
fn issue(number: u32) -> Value {
    issue_titled(number, None)
}

#[track_caller]
fn launch_in(size: (u32, u32), tasks: &Value) -> Page {
    let how = Open {
        size: Some(size),
        ..Open::default()
    };
    let seed = fill(
        include_str!("seeds/task_issue_links.js"),
        &[("TASKS", &tasks.to_string())],
    );
    let page = open_app(&how, &[&seed]);
    page.wait_for_selector("text=Kangentic", 15_000);
    page
}

/// The board with these tasks. The seed says what one can have.
#[track_caller]
fn launch(tasks: &Value) -> Page {
    launch_in(WINDOW, tasks)
}

fn card(page: &Page, task: &str) -> Locator {
    page.locator(&format!(r#"[data-task-id="{task}"]"#))
}

/// The row of a card with all its links.
fn links(page: &Page, task: &str) -> Locator {
    card(page, task).get_by_test_id("task-card-links")
}

fn issue_pill(page: &Page, task: &str) -> Locator {
    card(page, task).get_by_test_id("task-card-issues")
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

/// Opens the window of a task by a click on its title.
#[track_caller]
fn open_task(page: &Page, task: &str, title: &str) {
    card(page, task).get_by_text(title).first().click();
    dialog(page).wait_visible(5_000);
}

/// From now on the page keeps the addresses it hands to the browser of the computer.
#[track_caller]
fn watch_opened(page: &Page) {
    page.evaluate(
        "() => {
          window.__openedUrls = [];
          window.electronAPI.shell.openExternal = async (url) => { window.__openedUrls.push(url); };
        }",
    );
}

#[track_caller]
fn opened(page: &Page) -> Vec<String> {
    page.read("() => window.__openedUrls ?? []", Value::Null)
}

/// Where a part of a card is.
#[derive(Debug, Deserialize)]
struct Place {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

impl Place {
    fn width(&self) -> f64 {
        self.right - self.left
    }

    fn height(&self) -> f64 {
        self.bottom - self.top
    }

    fn middle(&self) -> f64 {
        f64::midpoint(self.top, self.bottom)
    }
}

/// Where these parts of a card are, all in one look.
#[track_caller]
fn places<const COUNT: usize>(page: &Page, task: &str, parts: [&str; COUNT]) -> [Place; COUNT] {
    let places: Vec<Place> = page.read(
        r#"([task, parts]) => parts.map((part) => {
          const { left, right, top, bottom } =
            document.querySelector(`[data-task-id="${task}"] [data-testid="${part}"]`).getBoundingClientRect();
          return { left, right, top, bottom };
        })"#,
        json!([task, parts.to_vec()]),
    );
    places
        .try_into()
        .unwrap_or_else(|places| panic!("the parts are {places:?}"))
}

/// The sizes have room to spare, because each system rounds and draws letters a little differently.
fn all_three_kinds() {
    set_timeout(45_000);
    let page = launch(&json!([{
        "id": "task-all", "title": "All three kinds", "lane": "To Do",
        "artifacts": [ARTIFACT], "issues": [issue_titled(7, Some("Login fails on Safari"))], "prNumber": 42,
        "description": "Safari drops the session cookie after the redirect.",
    }]));
    let row = links(&page, "task-all");
    let artifacts = card(&page, "task-all").get_by_test_id("task-card-artifacts");
    let pill = issue_pill(&page, "task-all");
    let pull_request = card(&page, "task-all").get_by_test_id("task-card-pr-link");
    expect(&row).to_be_visible();
    expect(&artifacts).to_be_visible();
    expect(&pill).to_be_visible();
    expect(&pull_request).to_be_visible();

    // The issue and then the artifact on the first line, the pull request below both of them.
    let [issue_at, artifact_at, pull_at, row_at, brief_at] = places(
        &page,
        "task-all",
        [
            "task-card-issues",
            "task-card-artifacts",
            "task-card-pr-link",
            "task-card-links",
            "task-card-description",
        ],
    );
    let first_line = format!("{issue_at:?} and {artifact_at:?}");
    assert!(issue_at.right <= artifact_at.left + 1.0, "{first_line}");
    assert!(
        (issue_at.middle() - artifact_at.middle()).abs() < 3.0,
        "{first_line}"
    );
    assert!(pull_at.top > issue_at.bottom, "{pull_at:?}");
    assert!((pull_at.left - issue_at.left).abs() < 2.0, "{pull_at:?}");
    assert!(
        (pull_at.right - artifact_at.right).abs() < 2.0,
        "{pull_at:?}"
    );

    for place in [&artifact_at, &issue_at, &pull_at] {
        assert!(place.height() > 20.0, "{place:?}");
        assert!(place.height() < 25.0, "{place:?}");
    }
    let gap = row
        .evaluate("(row) => parseFloat(getComputedStyle(row).columnGap)")
        .as_f64()
        .expect("the row has a gap");
    assert!(gap > 5.0, "{gap}");
    assert!(gap < 7.0, "{gap}");
    let across = artifact_at.left - issue_at.right;
    assert!((across - 6.0).abs() < 2.5, "{across}");
    let down = pull_at.top - issue_at.bottom;
    assert!((down - 6.0).abs() < 2.5, "{down}");

    // The description keeps the same distance.
    let below = brief_at.top - row_at.bottom;
    assert!(below > 5.0, "{below}");
    assert!(below < 7.5, "{below}");

    // The mark of the tracker and the title. The number is only in the name for a screen reader.
    expect(&pill).to_have_text("Login fails on Safari");
    expect(&pill).to_have_attribute("data-issue-tracker", "github");
    expect(&pill).to_have_attribute("data-issue-count", "1");
    expect(&pill.locator("svg")).to_have_count(1);
    expect(&pill).to_have_accessible_name("Open issue #7");
    expect(&row.locator("[data-stacked-pill]")).to_have_count(0);

    expect(&pull_request).to_have_text("#42");
    expect(&pull_request).to_have_accessible_name("PR #42");
    expect(&pull_request.locator("svg")).to_have_count(1);
    expect(&pull_request.locator(".lucide-external-link")).to_have_count(0);

    // Nothing says how many there are.
    expect(&row.locator("[data-count-step]")).to_have_count(0);
    expect(&artifacts).not().to_contain_text("artifact");
}

fn click_opens_the_issue() {
    let page = launch(&json!([
        { "id": "task-one", "title": "One issue", "lane": "To Do", "issues": [issue(7)] },
    ]));
    watch_opened(&page);
    issue_pill(&page, "task-one").click();
    poll(|| opened(&page)).until(|urls| *urls == [issue_url(7)]);
    expect(&dialog(&page)).to_have_count(0);
}

fn two_issues() {
    set_timeout(45_000);
    let long_title =
        "An issue title so long that it can never fit in half of a board card link row ".repeat(4);
    let page = launch(&json!([
        {
            "id": "task-two", "title": "Two issues", "lane": "To Do", "artifacts": [ARTIFACT],
            "issues": [issue(7), issue_titled(8, Some("Second issue"))],
        },
        {
            "id": "task-long", "title": "Long first title", "lane": "To Do",
            "issues": [issue_titled(9, Some(&long_title)), issue_titled(10, Some("Other"))],
        },
    ]));
    let pill = issue_pill(&page, "task-two");
    let menu = page.get_by_test_id("task-card-issues-menu");
    let rows = page.get_by_test_id("task-card-issues-menu-row");
    expect(&pill).to_be_visible();

    // The issues and the artifact each have one half of the row.
    let [issues_at, artifact_at] = places(
        &page,
        "task-two",
        ["task-card-issues", "task-card-artifacts"],
    );
    let both = format!("{issues_at:?} and {artifact_at:?}");
    assert!(
        (issues_at.width() - artifact_at.width()).abs() < 2.0,
        "{both}"
    );
    assert!(
        (artifact_at.left - issues_at.right - 6.0).abs() < 2.5,
        "{both}"
    );

    // A name that is cut leaves the arrow whole and inside.
    let long_pill = issue_pill(&page, "task-long");
    expect(&long_pill.locator("[data-stacked-pill]")).to_have_count(1);
    let measured = long_pill.evaluate(
        "(pill) => {
          const name = pill.querySelector('span.truncate');
          const outer = pill.getBoundingClientRect();
          const arrow = pill.querySelector('[data-stacked-pill]').getBoundingClientRect();
          return [name.scrollWidth > name.clientWidth + 1, arrow.width, arrow.left - outer.left, outer.right - arrow.right];
        }",
    );
    let (is_cut, width, room_left, room_right): (bool, f64, f64, f64) =
        serde_json::from_value(measured).expect("whether it is cut and three lengths");
    assert!(is_cut, "the whole title fits");
    assert!(width > 0.0, "{width}");
    assert!(room_left >= -0.5, "{room_left}");
    assert!(room_right >= -0.5, "{room_right}");

    // The first issue has no title, so its number stands there.
    expect(&pill.locator("[data-stacked-pill]")).to_have_count(1);
    expect(&issue_pill(&page, "task-two")).to_have_count(1);
    expect(&pill).to_have_text("#7");
    expect(&pill).to_have_attribute("data-issue-count", "2");
    expect(&pill).to_have_accessible_name("2 issues");

    // The menu lies outside of the card, so that no column cuts it.
    pill.click();
    expect(&menu).to_be_visible();
    expect(&dialog(&page)).to_have_count(0);
    expect(&card(&page, "task-two").get_by_test_id("task-card-issues-menu")).to_have_count(0);
    expect(&rows).to_have_count(2);
    expect(&rows.nth(0)).to_contain_text("#7");
    expect(&rows.nth(1)).to_contain_text("#8");
    expect(&rows.nth(1)).to_contain_text("Second issue");
    expect(&page.get_by_test_id("task-card-issues-menu-edit")).to_be_visible();

    watch_opened(&page);
    rows.nth(1).click();
    poll(|| opened(&page)).until(|urls| *urls == [issue_url(8)]);
    expect(&menu).to_be_hidden();
    expect(&dialog(&page)).to_have_count(0);

    // Escape closes the menu and opens no task.
    pill.click();
    expect(&menu).to_be_visible();
    page.press("Escape");
    expect(&menu).to_be_hidden();
    expect(&dialog(&page)).to_have_count(0);

    // By keyboard the arrows go round, and in the end the pill has the focus again.
    watch_opened(&page);
    pill.focus();
    page.press("Enter");
    expect(&menu).to_be_visible();
    let items = menu.get_by_role(&Role::of("menuitem"));
    expect(&items.first()).to_be_focused();
    page.press("ArrowUp");
    expect(&items.last()).to_be_focused();
    page.press("ArrowDown");
    expect(&items.first()).to_be_focused();
    page.press("ArrowDown");
    expect(&items.nth(1)).to_be_focused();
    page.press("Enter");
    poll(|| opened(&page)).until(|urls| *urls == [issue_url(8)]);
    expect(&menu).to_be_hidden();
    expect(&pill).to_be_focused();
}

fn many_issues_in_a_low_window() {
    let issues: Vec<Value> = (1..=30)
        .map(|number| issue_titled(number, Some(&format!("Issue number {number}"))))
        .collect();
    let page = launch_in(
        (1280, 600),
        &json!([{ "id": "task-many", "title": "Many issues", "lane": "To Do", "issues": issues }]),
    );
    issue_pill(&page, "task-many").click();
    let rows = page.get_by_test_id("task-card-issues-menu-row");
    expect(&rows).to_have_count(30);
    expect(&rows.first()).to_be_focused();

    let menu = page.get_by_test_id("task-card-issues-menu").bounding_box();
    assert!(menu.y >= 0.0, "{}", menu.y);
    assert!(menu.bottom() <= 600.0, "{}", menu.bottom());
    expect(&page.get_by_test_id("task-card-issues-menu-edit")).to_be_in_viewport_by(0.9);

    expect(&rows.last()).not().to_be_in_viewport();
    rows.first().hover();
    page.mouse_wheel(0.0, 3_000.0);
    expect(&rows.last()).to_be_in_viewport_by(0.9);
}

fn nothing_to_show() {
    let page = launch(&json!([
        { "id": "task-bare", "title": "No links at all", "lane": "To Do" },
        { "id": "task-art", "title": "Artifact only", "lane": "To Do", "artifacts": [ARTIFACT] },
    ]));
    expect(&card(&page, "task-art")).to_be_visible();
    expect(&links(&page, "task-art")).to_be_visible();
    expect(&issue_pill(&page, "task-art")).to_have_count(0);
    expect(&card(&page, "task-bare")).to_be_visible();
    expect(&links(&page, "task-bare")).to_have_count(0);
}

fn switches() {
    set_timeout(60_000);
    let page = launch(&json!([{
        "id": "task-all", "title": "All three kinds", "lane": "To Do",
        "artifacts": [ARTIFACT], "issues": [issue(7)], "prNumber": 42,
    }]));
    let row = links(&page, "task-all");
    let artifacts = card(&page, "task-all").get_by_test_id("task-card-artifacts");
    let pill = issue_pill(&page, "task-all");
    let pull_request = card(&page, "task-all").get_by_test_id("task-card-pr-link");
    expect(&artifacts).to_be_visible();
    expect(&pill).to_be_visible();
    expect(&pull_request).to_be_visible();

    open_settings(&page);
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Task"))
        .click();
    let artifacts_switch = page.get_by_test_id("setting-row-showTaskArtifacts");
    let issues_switch = page.get_by_test_id("setting-row-showTaskIssues");
    let pull_requests_switch = page.get_by_test_id("setting-row-showTaskPullRequests");
    for switch in [&artifacts_switch, &issues_switch, &pull_requests_switch] {
        expect(switch).to_have_attribute("aria-checked", "true");
    }

    artifacts_switch.click();
    expect(&artifacts_switch).to_have_attribute("aria-checked", "false");
    expect(&artifacts).to_have_count(0);
    expect(&pill).to_be_visible();
    expect(&pull_request).to_be_visible();

    issues_switch.click();
    expect(&issues_switch).to_have_attribute("aria-checked", "false");
    expect(&pill).to_have_count(0);
    expect(&pull_request).to_be_visible();
    expect(&row).to_be_visible();

    // The last one takes the row with it.
    pull_requests_switch.click();
    expect(&pull_requests_switch).to_have_attribute("aria-checked", "false");
    expect(&pull_request).to_have_count(0);
    expect(&row).to_have_count(0);

    // One that is on again brings back only its own kind.
    issues_switch.click();
    expect(&issues_switch).to_have_attribute("aria-checked", "true");
    expect(&pill).to_be_visible();
    expect(&artifacts).to_have_count(0);
    expect(&pull_request).to_have_count(0);
}

/// The part of the form that has the issues.
struct Issues {
    page: Page,
    field: Locator,
    rows: Locator,
    /// Where a user types the issue to link.
    input: Locator,
}

impl Issues {
    /// Opens the form of the only task there is, which is in To Do.
    #[track_caller]
    fn open(task: &Value) -> Self {
        let page = launch(&json!([task]));
        let text = |name: &str| task[name].as_str().expect("each task has it").to_owned();
        open_task(&page, &text("id"), &text("title"));
        Self {
            field: page.get_by_test_id("issues-field"),
            rows: page.get_by_test_id("issue-link-row"),
            input: page.get_by_test_id("issue-link-add-input"),
            page,
        }
    }

    #[track_caller]
    fn press_add(&self) {
        self.page.get_by_test_id("issue-link-add").click();
    }

    #[track_caller]
    fn link(&self, text: &str) {
        self.input.fill(text);
        self.input.press("Enter");
    }

    #[track_caller]
    fn remove(&self, place: usize) {
        self.rows
            .nth(place)
            .get_by_test_id("issue-link-remove")
            .click();
    }

    #[track_caller]
    fn save(&self) {
        dialog(&self.page)
            .get_by_role(&Role::named("button", "Save"))
            .click();
    }

    /// The changes of links that were sent to the core. Of each new link only these fields are kept, because the rest is of no matter.
    #[track_caller]
    fn sent_changes(&self, fields: &[&str]) -> Vec<Value> {
        let mut sent: Vec<Value> = self.page.read(
            "() => (window.electronAPI.tasks.__updateCalls ?? [])
              .map((call) => call.issueLinkChanges).filter((changes) => changes !== undefined)",
            Value::Null,
        );
        for changes in &mut sent {
            let added = changes.get_mut("add").and_then(Value::as_array_mut);
            for link in added.into_iter().flatten() {
                if let Some(link) = link.as_object_mut() {
                    link.retain(|name, _| fields.contains(&name.as_str()));
                }
            }
        }
        sent
    }
}

fn editing() {
    set_timeout(60_000);
    // It has a pull request of its own, so that the field has one to refuse.
    let issues = Issues::open(&json!({
        "id": "task-edit", "title": "Edit issues", "lane": "To Do", "issues": [issue(7)], "prNumber": 9,
    }));
    let Issues {
        page,
        field,
        rows,
        input,
    } = &issues;
    expect(field).to_be_visible();

    // The title of the saved one is still to come.
    expect(rows).to_have_count(1);
    expect(&rows.first()).to_contain_text("#7");
    expect(&rows.first().get_by_test_id("issue-link-title-pending")).to_be_visible();

    // A refusal keeps what was typed.
    page.evaluate(
        "() => { window.__mockResolveIssueLinkResult = { ok: false, refusal: 'not-found', message: 'No such issue.' }; }",
    );
    issues.press_add();
    expect(input).to_be_focused();
    input.press_sequentially("#99");
    input.press("Enter");
    expect(&field.get_by_text("That issue was not found.")).to_be_visible();
    expect(input).to_have_value("#99");
    expect(rows).to_have_count(1);

    // One that is found becomes a row, and the input is empty again.
    page.evaluate("() => { window.__mockResolveIssueLinkResult = undefined; }");
    issues.link("#12");
    expect(rows).to_have_count(2);
    expect(&rows.nth(1)).to_contain_text("#12");
    expect(input).to_have_value("");
    expect(&field.get_by_text("That issue was not found.")).to_have_count(0);

    // A pull request of another repository is linked as an issue is.
    issues.link("https://github.com/microsoft/winget-pkgs/pull/474339");
    expect(rows).to_have_count(3);
    expect(&rows.nth(2)).to_contain_text("#474339");
    expect(input).to_have_value("");
    issues.remove(2);
    expect(rows).to_have_count(2);

    // The task's own one is on the card already. To remove a row closes the input, so it opens again.
    let own = "https://github.com/owner/repo/pull/9";
    issues.press_add();
    expect(input).to_be_focused();
    issues.link(own);
    expect(&field.get_by_text(OWN_PULL_REQUEST)).to_be_visible();
    expect(input).to_have_value(own);
    expect(rows).to_have_count(2);
    input.fill("");
    input.press("Escape");

    issues.remove(0);
    expect(rows).to_have_count(1);
    expect(&rows.first()).to_contain_text("#12");

    issues.save();
    expect(&issue_pill(page, "task-edit")).to_have_text("#12");
    let sent = issues.sent_changes(&["url", "tracker", "display_id"]);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        sent[0],
        json!({
            "add": [{ "url": issue_url(12), "tracker": "github", "display_id": "#12" }],
            "remove": [issue_url(7)],
        })
    );
}

fn bitbucket() {
    let issues = Issues::open(&json!({
        "id": "task-bitbucket", "title": "Bitbucket links", "lane": "To Do",
        "prUrl": "https://bitbucket.org/acme/web/pull-requests/7",
    }));
    let error = issues.page.get_by_test_id("issue-link-error");
    expect(&issues.field).to_be_visible();
    issues.press_add();
    expect(&issues.input).to_be_focused();

    // The task's own one, with www, other capitals and a page below it.
    let own = "https://www.bitbucket.org/Acme/Web/pull-requests/7/diff";
    issues.link(own);
    expect(&error).to_contain_text(OWN_PULL_REQUEST);
    expect(&issues.input).to_have_value(own);
    expect(&issues.rows).to_have_count(0);

    issues.link("https://bitbucket.org/acme/api/pull-requests/3");
    expect(&issues.rows).to_have_count(1);
    expect(&issues.rows.first()).to_contain_text("#3");
    expect(&issues.input).to_have_value("");
    expect(&error).to_have_count(0);
}

fn save_waits_for_the_lookup() {
    let issues = Issues::open(&json!({
        "id": "task-pending", "title": "Pending lookup", "lane": "To Do", "issues": [],
    }));
    // The answer comes only when the test lets it go.
    issues.page.evaluate_with(
        "(link) => {
          window.__mockResolveIssueLinkResult = () => new Promise((resolve) => {
            window.__releaseIssueLookup = () => resolve({ ok: true, link });
          });
        }",
        issue_titled(12, Some("Held lookup")),
    );
    issues.press_add();
    issues.link("#12");
    expect(&issues.page.get_by_test_id("issue-link-resolving")).to_be_visible();

    issues.save();
    issues
        .page
        .evaluate("() => { window.__releaseIssueLookup?.(); }");
    expect(&issue_pill(&issues.page, "task-pending")).to_have_text("Held lookup");
    let sent = issues.sent_changes(&["url", "display_id"]);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        sent[0],
        json!({ "add": [{ "url": issue_url(12), "display_id": "#12" }] })
    );
}

fn edit_taken_back() {
    let issues = Issues::open(&json!({
        "id": "task-noop", "title": "No change", "lane": "To Do", "issues": [issue(7)],
    }));
    issues.remove(0);
    expect(&issues.rows).to_have_count(0);
    issues.press_add();
    // To link the same one again takes the removal back, and adds no second one.
    issues.link("#7");
    expect(&issues.rows).to_have_count(1);
    issues.input.press("Escape");

    issues.save();
    expect(&dialog(&issues.page))
        .timeout(8_000)
        .to_have_count(0);
    // How many links each save changed.
    let changed: Vec<usize> = issues.page.read(
        "() => (window.electronAPI.tasks.__updateCalls ?? []).map(({ issueLinkChanges: changes }) =>
          (changes?.add?.length ?? 0) + (changes?.remove?.length ?? 0))",
        Value::Null,
    );
    assert!(changed.iter().all(|links| *links == 0), "{changed:?}");
}

fn actions(page: &Page) -> Locator {
    dialog(page).get_by_role(&Role::exactly("button", "Actions"))
}

fn window_of_one_issue() {
    set_timeout(60_000);
    let page = launch(&json!([{
        "id": "task-window", "title": "Window issues", "lane": "Code Review", "issues": [issue(7)], "running": true,
    }]));
    open_task(&page, "task-window", "Window issues");
    let button = dialog(&page).get_by_test_id("issues-button");
    expect(&button).to_be_visible();
    expect(&button).to_have_accessible_name("Open issue #7");

    actions(&page).click();
    let link_item = page.get_by_test_id("kebab-link-issue");
    let open_item = page.get_by_test_id("kebab-open-issue");
    expect(&link_item).to_be_visible();
    expect(&open_item).to_be_visible();
    expect(&link_item).to_contain_text("Link issue...");
    expect(&open_item).to_contain_text("Open issue #7");
    assert!(
        link_item.bounding_box().y < open_item.bounding_box().y,
        "to link comes first"
    );

    watch_opened(&page);
    open_item.click();
    poll(|| opened(&page)).until(|urls| *urls == [issue_url(7)]);

    // To link one opens the form, ready to type.
    actions(&page).click();
    link_item.click();
    expect(&page.get_by_test_id("issues-field")).to_be_visible();
    expect(&page.get_by_test_id("issue-link-add-input")).to_be_focused();
}

fn window_of_several_issues() {
    set_timeout(60_000);
    let page = launch(&json!([{
        "id": "task-many", "title": "Many window issues", "lane": "Code Review",
        "issues": [issue(7), issue_titled(8, Some("Second"))], "running": true,
    }]));
    open_task(&page, "task-many", "Many window issues");
    actions(&page).click();
    expect(&page.get_by_test_id("kebab-link-issue")).to_be_visible();
    expect(&page.get_by_test_id("kebab-open-issue")).to_have_count(0);
    // The pointer alone opens it. A click after that would close it again.
    page.get_by_test_id("kebab-issues-button").hover();
    let flyout = page.get_by_test_id("kebab-issues-flyout");
    expect(&flyout).to_be_visible();
    expect(&flyout.locator("[data-issue-url]")).to_have_count(2);
}
