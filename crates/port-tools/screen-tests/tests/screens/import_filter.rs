//! The dialog that lists the items of a source to import. It shows at once what was kept from the last time, asks the provider in the
//! background, and then shows both together. The search and the filters look only through what is there and never ask again.
use serde_json::{Value, json};

use super::import_sources::{SAVED_AT, import_dialog, launch_project, popover, put, show_sources};
use crate::app::{WINDOW_FLOOR, create_project, launch_page, settle_frames};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Page, console_errors, unexpected_errors};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "ImportDialog - filter and reconcile behaviour > a source of a kind this build does not know says so and does not load for ever",
        unknown_kind,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > a cache-read failure is non-fatal and the reconcile still populates the list",
        failed_cache,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > clearFilters clears the client-side filter without triggering a reconcile",
        clears_filters,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > typing narrows visible rows immediately with no reconcile round-trip",
        typing_narrows,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > clicking a single row checkbox checks only that row",
        checks_one_row,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > filter facets populate from the loaded set, with no manual load-more",
        choices_of_a_filter,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > a filter set while the reconcile is still in flight keeps matching items that arrive after",
        filter_before_the_items,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > virtualization renders a windowed subset of a large list",
        long_list,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > the open/closed/all toggle filters client-side by stateCategory with no reconcile",
        open_closed_all,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > closing the dialog mid-reconcile stops further reconciles with no unmounted-component error",
        closes_while_it_asks,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > a reconcile failure shows the error banner, and Retry clears it once it succeeds",
        fails_and_retries,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > select-all becomes unchecked once the reconcile adds more selectable items",
        select_all_gets_stale,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > the all-imported empty state shows Refresh, and clicking it re-runs reconcile",
        all_imported,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > the all-imported empty-state message is suppressed while a reconcile is still in flight",
        not_all_imported_yet,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > a malformed reconcile response (non-array issues) shows the error banner with Retry",
        malformed_answer,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > searching an issue number matches the ID the row prints, with or without the \"#\"",
        finds_a_number,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > searching a number on a github_projects source matches the URL-derived ID, not externalId",
        finds_a_number_of_a_project,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > searching matches the other fields the row prints - a label and an assignee",
        finds_label_and_assignee,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > searching text that appears only in an issue description matches nothing",
        never_the_description,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > a query spanning two haystack fields (no separator) matches nothing, but a query within one field still matches",
        never_across_fields,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > a literal internal \"#\" in the query is preserved, not globally stripped",
        keeps_an_inner_hash,
    ),
    (
        "ImportDialog - filter and reconcile behaviour > a query that normalizes to empty (a lone \"#\") is not treated as an active filter",
        lone_hash,
    ),
    (
        "ImportDialog - execute result toast > a truthy detailUnavailable on the execute result is reported in the success toast",
        without_comments,
    ),
    (
        "ImportDialog - execute result toast > an absent detailUnavailable on the execute result reports no comment-unavailable segment",
        with_comments,
    ),
    (
        "ImportPopover - collapse scoped to its mount site > the empty-state trigger keeps its text at a width where the toolbar trigger goes icon-only",
        two_buttons,
    ),
]);

const SOON: u64 = 3_000;
const LOADED: u64 = 8_000;
/// What a case may take.
const CASE: u64 = 30_000;
const GITHUB_ISSUES: &str = "org/repo GitHub Issues";

/// An open item of GitHub that nobody has imported.
fn issue(id: &str, title: &str) -> Value {
    json!({
        "externalId": id,
        "externalSource": "github_issues",
        "externalUrl": format!("https://github.com/org/repo/issues/{id}"),
        "title": title,
        "body": "",
        "labels": [],
        "assignee": null,
        "state": "open",
        "stateCategory": "open",
        "workItemType": "",
        "createdAt": "2025-01-01T00:00:00.000Z",
        "updatedAt": "2025-01-01T00:00:00.000Z",
        "alreadyImported": false,
        "fileAttachments": [],
        "attachmentCount": 0,
    })
}

/// The same with other fields.
fn issue_with(id: &str, title: &str, fields: Value) -> Value {
    let mut issue = issue(id, title);
    if let (Some(issue), Value::Object(fields)) = (issue.as_object_mut(), fields) {
        issue.extend(fields);
    }
    issue
}

/// What the provider answers when it has these items.
fn found(issues: &[Value]) -> Value {
    json!({ "issues": issues, "added": issues.len(), "updated": 0, "removed": 0 })
}

/// A project with one saved source and the import dialog of that source.
struct Import {
    page: Page,
}

impl Import {
    /// The project with a source for the issues of GitHub. `mock` is what the mock answers.
    #[track_caller]
    fn prepare(name: &str, mock: &Value) -> Self {
        let source = json!({
            "id": "gh-issues-src",
            "source": "github_issues",
            "label": GITHUB_ISSUES,
            "repository": "org/repo",
            "url": "https://github.com/org/repo",
            "createdAt": SAVED_AT,
        });
        Self::prepare_source(name, &source, mock)
    }

    #[track_caller]
    fn prepare_source(name: &str, source: &Value, mock: &Value) -> Self {
        set_timeout(CASE);
        let page = launch_page();
        put(&page, &json!({ "__mockImportSourcesPreset": [source] }));
        put(&page, mock);
        create_project(&page, name);
        Self { page }
    }

    /// The dialog of the issues of GitHub, once the provider has these items or what was kept is there.
    #[track_caller]
    fn open(name: &str, mock: &Value) -> Self {
        let import = Self::prepare(name, mock);
        import.show(GITHUB_ISSUES);
        import.wait_loaded();
        import
    }

    /// The same, where the provider has these items and nothing was kept.
    #[track_caller]
    fn open_found(name: &str, issues: &[Value]) -> Self {
        Self::open(name, &json!({ "__mockImportReconcile": found(issues) }))
    }

    /// Opens the dialog of a source, and does not wait for its items.
    #[track_caller]
    fn show(&self, source: &str) {
        show_sources(&self.page);
        expect(&popover(&self.page)).to_be_visible();
        self.page.get_by_text(source).click();
        self.dialog().wait_visible(LOADED);
    }

    #[track_caller]
    fn wait_loaded(&self) {
        expect(&self.loading()).timeout(LOADED).to_have_count(0);
    }

    /// Waits until the provider has answered.
    #[track_caller]
    fn wait_synced(&self) {
        expect(&self.syncing()).timeout(LOADED).to_have_count(0);
    }

    fn dialog(&self) -> Locator {
        import_dialog(&self.page)
    }

    /// Stands in place of the list while there is nothing to show.
    fn loading(&self) -> Locator {
        self.page.get_by_test_id("import-loading")
    }

    /// Is there while the provider is asked.
    fn syncing(&self) -> Locator {
        self.page.get_by_test_id("import-syncing")
    }

    fn row(&self, id: &str) -> Locator {
        self.page.get_by_test_id(&format!("import-issue-{id}"))
    }

    fn check_box(&self, id: &str) -> Locator {
        self.row(id).locator(r#"input[type="checkbox"]"#)
    }

    fn import_button(&self) -> Locator {
        self.page.get_by_test_id("import-execute-btn")
    }

    /// Says that a filter left nothing.
    fn nothing_matches(&self) -> Locator {
        self.page.get_by_test_id("import-empty-state-message")
    }

    fn clear_filters(&self) -> Locator {
        self.page.get_by_test_id("import-clear-filters-btn")
    }

    fn retry(&self) -> Locator {
        self.dialog().get_by_role(&Role::named("button", "Retry"))
    }

    #[track_caller]
    fn search(&self, words: &str) {
        self.page.get_by_test_id("import-search").fill(words);
    }

    /// Searches, and looks that some rows are there and others are not.
    #[track_caller]
    fn expect_search(&self, words: &str, shown: &[&str], gone: &[&str]) {
        self.search(words);
        for id in shown {
            expect(&self.row(id)).timeout(SOON).to_be_visible();
        }
        for id in gone {
            expect(&self.row(id)).timeout(SOON).to_have_count(0);
        }
    }

    #[track_caller]
    fn expect_rows(&self, ids: &[&str]) {
        for id in ids {
            expect(&self.row(id)).to_be_visible();
        }
    }

    /// How often the provider was asked.
    #[track_caller]
    fn asked(&self) -> u64 {
        self.page
            .read("() => window.__mockImportReconcileCallCount ?? 0", ())
    }

    /// How it was asked the last time: `full`, or `incremental` for what has changed since.
    #[track_caller]
    fn last_mode(&self) -> Value {
        self.page
            .evaluate("() => window.__mockImportReconcileLastArgs?.mode ?? null")
    }
}

fn unknown_kind() {
    let source = json!({
        "id": "later-src",
        "source": "tracker_of_a_later_version",
        "label": "From a later version",
        "repository": "org/repo",
        "url": "https://example.com/org/repo",
        "createdAt": SAVED_AT,
    });
    let import = Import::prepare_source("import-unknown-kind", &source, &json!({}));
    // What the core answers for a kind that it has nothing for.
    import.page.evaluate(
        "() => {
          window.__mockImportCheckCli = (source) => (
            { available: false, authenticated: false, error: `Unsupported source: ${source}` }
          );
        }",
    );
    import.show("From a later version");
    import.wait_loaded();
    expect(&import.dialog()).to_contain_text("Unsupported source: tracker_of_a_later_version");
    expect(&import.loading()).to_have_count(0);
    import.wait_synced();
    assert_eq!(import.asked(), 0);
}

fn failed_cache() {
    let import = Import::open(
        "import-cache-read-failure",
        &json!({
            "__mockImportGetCachedFailUntilCleared": true,
            "__mockImportReconcile": found(&[issue("issue-501", "Arrived via reconcile")]),
        }),
    );
    expect(&import.row("issue-501")).to_be_visible();
    expect(&import.retry()).to_have_count(0);
}

fn clears_filters() {
    let import = Import::open_found(
        "import-clear-refetch-test",
        &[issue("task-clear-test", "Task that clears search")],
    );
    let asked = import.asked();
    assert!(asked >= 1);

    import.search("search term");
    expect(&import.nothing_matches())
        .timeout(SOON)
        .to_be_visible();
    assert_eq!(import.asked(), asked);

    import.clear_filters().click();
    expect(&import.row("task-clear-test"))
        .timeout(SOON)
        .to_be_visible();
    assert_eq!(import.asked(), asked);
}

fn typing_narrows() {
    let import = Import::open_found(
        "import-live-filter-test",
        &[
            issue("alpha-1", "Alpha: fix the login bug"),
            issue("beta-2", "Beta: add dark mode"),
            issue("gamma-3", "Gamma: improve performance"),
        ],
    );
    import.expect_rows(&["alpha-1", "beta-2", "gamma-3"]);
    let asked = import.asked();
    import.expect_search("alpha", &["alpha-1"], &["beta-2", "gamma-3"]);
    assert_eq!(import.asked(), asked);
}

fn checks_one_row() {
    let import = Import::open_found(
        "import-toggle-signature-test",
        &[
            issue("alpha-1", "Alpha: fix the login bug"),
            issue("beta-2", "Beta: add dark mode"),
        ],
    );
    import.expect_rows(&["alpha-1", "beta-2"]);
    import.check_box("alpha-1").click();
    expect(&import.check_box("alpha-1")).to_be_checked();
    expect(&import.check_box("beta-2")).not().to_be_checked();
    expect(&import.import_button()).to_contain_text("Import (1)");
}

fn choices_of_a_filter() {
    let import = Import::open_found(
        "import-facets-test",
        &[
            issue("facet-1", "First facet issue"),
            issue_with(
                "facet-2",
                "Second facet issue",
                json!({ "state": "triaged" }),
            ),
        ],
    );
    import.expect_rows(&["facet-1", "facet-2"]);
    let status = import.page.locator("button").having_text("Status");
    status.click();
    for state in ["open", "triaged"] {
        let choice = format!("filter-option-status-{state}");
        expect(&import.page.get_by_test_id(&choice)).to_be_visible();
    }

    // The filters are at the right end of the dialog, so the list ends where its button does and goes to the left.
    let menu = import.page.get_by_test_id("filter-menu-status");
    expect(&menu).to_be_visible();
    let apart = menu.bounding_box().right() - status.bounding_box().right();
    assert!(apart.abs() <= 2.0, "they are {apart} pixels apart");
}

fn filter_before_the_items() {
    let kept = issue("early-issue", "Loaded first");
    let import = Import::open(
        "import-live-reeval-test",
        &json!({
            "__mockImportCached": { "issues": [kept] },
            "__mockImportReconcileDelayMs": 2_000,
            "__mockImportReconcile": found(&[kept.clone(), issue("late-issue", "Loaded later")]),
        }),
    );
    expect(&import.row("early-issue")).to_be_visible();
    expect(&import.syncing()).to_be_visible();

    // Only an item that is not there yet has these words.
    import.search("Loaded later");
    import.wait_synced();
    expect(&import.row("late-issue"))
        .timeout(SOON)
        .to_be_visible();
}

fn long_list() {
    const COUNT: usize = 60;
    // The newest comes first, so each is a minute older than the one before it.
    let issues: Vec<Value> = (0..COUNT)
        .map(|place| {
            let minutes = COUNT - place;
            let made = format!("2025-01-01T{:02}:{:02}:00.000Z", minutes / 60, minutes % 60);
            issue_with(
                &format!("bulk-{place}"),
                &format!("Bulk issue number {place}"),
                json!({ "createdAt": made, "updatedAt": made }),
            )
        })
        .collect();
    let import = Import::open_found("import-virtualization-test", &issues);
    expect(&import.row("bulk-0")).to_be_visible();
    // The dialog counts all of them, and draws only those near the part that shows.
    expect(&import.page.locator("text=/60 of 60 items/")).to_be_visible();
    let drawn = import
        .page
        .locator(r#"[data-testid^="import-issue-bulk-"]"#)
        .count();
    assert!(drawn > 0);
    assert!(drawn < COUNT, "it draws {drawn}");
}

fn open_closed_all() {
    let import = Import::open_found(
        "import-state-toggle-test",
        &[
            issue("open-1", "An open item"),
            issue_with(
                "closed-1",
                "A closed item",
                json!({ "state": "closed", "stateCategory": "closed" }),
            ),
        ],
    );
    let (open, closed) = (import.row("open-1"), import.row("closed-1"));
    expect(&open).to_be_visible();
    expect(&closed).to_have_count(0);
    let asked = import.asked();
    let choose = |name: &'static str| {
        import
            .dialog()
            .get_by_role(&Role::named("button", name))
            .click();
    };

    choose("Closed");
    expect(&closed).timeout(SOON).to_be_visible();
    expect(&open).to_have_count(0);
    choose("All");
    expect(&open).timeout(SOON).to_be_visible();
    expect(&closed).to_be_visible();
    assert_eq!(import.asked(), asked);
}

fn closes_while_it_asks() {
    let import = Import::prepare(
        "import-unmount-cancel-test",
        &json!({
            "__mockImportCached": { "issues": [] },
            "__mockImportReconcileDelayMs": 2_000,
            "__mockImportReconcile": found(&[issue("unmount-1", "Unmount test issue")]),
        }),
    );
    // Only what comes from here on is about the dialog.
    let said_before = console_errors().len();
    import.page.evaluate(
        "() => {
          window.__answered = 0;
          const backlog = window.electronAPI.backlog;
          const original = backlog.importReconcile;
          backlog.importReconcile = async (input) => {
            try {
              return await original(input);
            } finally {
              window.__answered += 1;
            }
          };
        }",
    );
    import.show(GITHUB_ISSUES);
    expect(&import.loading()).to_be_visible();
    let asked = import.asked();
    assert!(asked >= 1);

    import
        .dialog()
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    expect(&import.dialog()).timeout(SOON).to_have_count(0);

    // The next question would come with the answer to this one. So the test waits for the answer, and for what the page draws after it.
    let answered = || -> u64 { import.page.read("() => window.__answered", ()) };
    poll(answered)
        .timeout(20_000)
        .until(|answered| *answered >= asked);
    settle_frames(&import.page, 2);
    assert_eq!(import.asked(), asked);
    assert_eq!(unexpected_errors(), Vec::<String>::new());
    let said = console_errors().split_off(said_before);
    assert_eq!(said, Vec::<String>::new());
}

fn fails_and_retries() {
    let import = Import::prepare(
        "import-error-retry-test",
        &json!({ "__mockImportReconcileFailUntilCleared": true }),
    );
    import.show(GITHUB_ISSUES);
    let banner = import.page.get_by_text("Mock import reconcile failure");
    expect(&banner).to_be_visible();
    expect(&import.retry()).to_be_visible();

    put(
        &import.page,
        &json!({
            "__mockImportReconcileFailUntilCleared": false,
            "__mockImportReconcile": found(&[issue("retry-success-issue", "Recovered after retry")]),
        }),
    );
    import.retry().click();
    expect(&banner).to_have_count(0);
    expect(&import.row("retry-success-issue")).to_be_visible();
    // Only Refresh asks for all of it again.
    assert_eq!(import.last_mode(), "incremental");
}

fn select_all_gets_stale() {
    let kept = issue("select-cached", "Cached selectable");
    let import = Import::open(
        "import-select-all-staleness-test",
        &json!({
            "__mockImportCached": { "issues": [kept] },
            "__mockImportReconcileDelayMs": 1_500,
            "__mockImportReconcile": found(&[
                kept.clone(),
                issue("select-new", "Reconciled selectable"),
            ]),
        }),
    );
    expect(&import.row("select-cached")).to_be_visible();
    expect(&import.syncing()).to_be_visible();
    let select_all = import.page.get_by_test_id("import-select-all");
    select_all.click();
    expect(&select_all).to_be_checked();
    expect(&import.import_button()).to_contain_text("Import (1)");

    // The one that comes is not chosen, so not all are.
    import.wait_synced();
    expect(&import.row("select-new")).to_be_visible();
    expect(&select_all).not().to_be_checked();
    expect(&import.import_button()).to_contain_text("Import (1)");
}

fn all_imported() {
    let import = Import::open_found(
        "import-all-imported-test",
        &[issue_with(
            "already-imported-1",
            "Already imported issue",
            json!({ "alreadyImported": true }),
        )],
    );
    // Imported items are hidden at first, so none is left.
    expect(&import.page.get_by_text("All items have been imported"))
        .timeout(SOON)
        .to_be_visible();
    let refresh = import
        .page
        .get_by_role(&Role::named("button", "Refresh to check for new items"));
    expect(&refresh).to_be_visible();
    let asked = import.asked();
    refresh.click();
    poll(|| import.asked())
        .timeout(SOON)
        .until(|now| *now > asked);
    assert_eq!(import.last_mode(), "full");
}

fn not_all_imported_yet() {
    let imported = issue_with(
        "midstream-imported-1",
        "Cached imported issue",
        json!({ "alreadyImported": true }),
    );
    let import = Import::open(
        "import-allimported-midstream-test",
        &json!({
            "__mockImportCached": { "issues": [imported] },
            "__mockImportReconcileDelayMs": 1_500,
            "__mockImportReconcile": found(&[
                imported.clone(),
                issue("midstream-fresh-2", "Reconciled fresh issue"),
            ]),
        }),
    );
    expect(&import.syncing()).to_be_visible();
    // One look now. To wait for 0 would pass as soon as the words went away.
    let claims = import
        .page
        .get_by_text("All items have been imported")
        .count();
    assert_eq!(claims, 0);

    import.wait_synced();
    expect(&import.row("midstream-fresh-2"))
        .timeout(SOON)
        .to_be_visible();
}

fn malformed_answer() {
    let import = Import::prepare(
        "import-malformed-response-test",
        &json!({ "__mockImportReconcile": { "issues": null } }),
    );
    import.show(GITHUB_ISSUES);
    expect(&import.dialog().locator(".text-danger").last()).to_be_visible();
    expect(&import.retry()).to_be_visible();
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

fn finds_a_number() {
    let import = Import::open_found(
        "import-id-search-issues-test",
        &[
            issue(
                "276",
                "Stop a close during the entrance animation sticking open",
            ),
            issue("981", "Unrelated sibling issue"),
        ],
    );
    import.expect_rows(&["276", "981"]);
    for words in ["276", "#276", "  #276  "] {
        import.expect_search(words, &["276"], &["981"]);
    }
}

/// An item of a project board has an id that nobody sees. The row takes its number from the link.
fn finds_a_number_of_a_project() {
    const WANTED: &str = "PVTI_lADOAAAAAAB1c2zgABCDEF";
    const OTHER: &str = "PVTI_lADOAAAAAAB1c2zgUVWXYZ";
    let item = |id: &str, title: &str, number: u32| {
        issue_with(
            id,
            title,
            json!({
                "externalSource": "github_projects",
                "externalUrl": format!("https://github.com/org/repo/issues/{number}"),
            }),
        )
    };
    let import = Import::prepare_source(
        "import-id-search-projects-test",
        &json!({
            "id": "gh-projects-src",
            "source": "github_projects",
            "label": "org/repo Roadmap Project",
            "repository": "org/repo",
            "url": "https://github.com/orgs/org/projects/7",
            "createdAt": SAVED_AT,
        }),
        &json!({ "__mockImportReconcile": found(&[
            item(WANTED, "Project item whose number lives in the URL", 512),
            item(OTHER, "Unrelated project item", 640),
        ]) }),
    );
    import.show("org/repo Roadmap Project");
    import.wait_loaded();
    import.expect_rows(&[WANTED, OTHER]);
    for words in ["512", "#512"] {
        import.expect_search(words, &[WANTED], &[OTHER]);
    }
}

fn finds_label_and_assignee() {
    let import = Import::open_found(
        "import-label-assignee-search-test",
        &[
            issue_with(
                "701",
                "Drag target keeps its position",
                json!({ "labels": ["regression"], "assignee": "Sample-User" }),
            ),
            issue_with(
                "702",
                "Unrelated sibling issue",
                json!({ "labels": ["docs"], "assignee": "someone-else" }),
            ),
        ],
    );
    import.expect_rows(&["701", "702"]);
    for words in ["regression", "sample-user", "@sample-user"] {
        import.expect_search(words, &["701"], &["702"]);
    }
}

/// The row does not show the description, so nobody could see why it was found.
fn never_the_description() {
    let import = Import::open_found(
        "import-description-excluded-test",
        &[
            issue_with(
                "335",
                "Creating a new task should open the task modal directly",
                json!({ "body": "Fixed by #332." }),
            ),
            issue_with(
                "336",
                "Unrelated sibling issue",
                json!({ "body": "Mentions the swimlane reordering behaviour." }),
            ),
        ],
    );
    import.expect_rows(&["335", "336"]);
    import.expect_search("332", &[], &["335", "336"]);
    import.expect_search("swimlane", &[], &["335", "336"]);
    import.expect_search("335", &["335"], &["336"]);
}

fn never_across_fields() {
    let import = Import::open_found(
        "import-id-search-separator-test",
        &[
            issue_with(
                "501",
                "Zebra crossing needs a redesign",
                json!({ "workItemType": "Bug" }),
            ),
            issue("999", "Unrelated sibling issue"),
        ],
    );
    import.expect_rows(&["501", "999"]);
    // The number and the first letter of the title, and then the end of the title and the first letter of the type.
    import.expect_search("501z", &[], &["501", "999"]);
    import.expect_search("501", &["501"], &["999"]);
    import.expect_search("designb", &[], &["501", "999"]);
}

fn keeps_an_inner_hash() {
    let import = Import::open_found(
        "import-hash-anchor-search-test",
        &[
            issue("601", "Cannot detect the c# compiler on PATH"),
            issue("602", "References the cache subsystem"),
        ],
    );
    import.expect_rows(&["601", "602"]);
    import.expect_search("c#", &["601"], &["602"]);
}

fn lone_hash() {
    let import = Import::open_found("import-empty-normalized-filter-test", &[]);
    let no_items = import.page.get_by_text("No items found");
    expect(&no_items).timeout(SOON).to_be_visible();
    // Without its `#` nothing is left to search for, so no filter is to blame for the empty list.
    import.search("#");
    expect(&no_items).timeout(SOON).to_be_visible();
    expect(&import.nothing_matches()).to_have_count(0);
    expect(&import.clear_filters()).to_have_count(0);
}

/// Imports one item. `result` is what the core says of the import.
#[track_caller]
fn import_one(name: &str, id: &str, result: &Value) -> Import {
    let import = Import::open(
        name,
        &json!({
            "__mockImportReconcile": found(&[issue(id, "Item with comments")]),
            "__mockImportExecutePreset": result,
        }),
    );
    expect(&import.row(id)).to_be_visible();
    import.check_box(id).click();
    expect(&import.import_button()).to_be_enabled();
    import.import_button().click();
    import
}

/// The import went well, and the notice still has to say that something is missing.
fn without_comments() {
    let import = import_one(
        "import-detail-unavailable-test",
        "detail-unavailable-1",
        &json!({
            "imported": 1,
            "skippedDuplicates": 0,
            "skippedAttachments": 0,
            "detailUnavailable": 1,
            "items": [],
        }),
    );
    let toast = import
        .page
        .get_by_test_id("toast")
        .having_text("comments unavailable for 1");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Issues imported");
    expect(&toast.get_by_test_id("toast-body"))
        .to_have_text("1 imported, comments unavailable for 1 item.");
}

fn with_comments() {
    let import = import_one(
        "import-detail-available-test",
        "detail-available-1",
        &json!({
            "imported": 1,
            "skippedDuplicates": 0,
            "skippedAttachments": 0,
            "items": [],
        }),
    );
    let toast = import
        .page
        .get_by_test_id("toast")
        .having_text("Issues imported");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("1 imported.");
    expect(&toast).not().to_contain_text("comments unavailable");
}

fn two_buttons() {
    set_timeout(CASE);
    let page = launch_project("import-popover-empty-state-mount-test");
    page.get_by_test_id("view-toggle-backlog").click();
    page.get_by_test_id("backlog-view").wait_visible(10_000);
    // The toolbar has no room for words in the smallest window.
    page.set_viewport_size(WINDOW_FLOOR.0, WINDOW_FLOOR.1);

    // An empty backlog has a button too, below that of the toolbar.
    let buttons = page.get_by_test_id("import-sources-btn");
    expect(&buttons).to_have_count(2);
    expect(&buttons.first().locator("span")).to_be_hidden();
    let in_backlog = buttons.last();
    expect(&in_backlog.locator("span")).to_be_visible();
    expect(&in_backlog).to_contain_text("Import Tasks");
}
