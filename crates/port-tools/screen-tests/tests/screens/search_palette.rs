//! Quick Find: the keys that open it, what it lists, and where each row leads.
use serde_json::{Value, json};

use crate::app::{fill, launch_seeded, page_now};
use crate::board::{let_any_close_finish, toast_count_right_now};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Page, unexpected_errors};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Search Palette > Ctrl+Shift+F opens the palette",
        open_and_close,
    ),
    (
        "Search Palette > Quick Find never starts the embedding worker, even with semantic search on",
        never_warms_the_model,
    ),
    (
        "Search Palette > the last row offers to ask the Knowledge Graph, and ArrowDown reaches it past the hits",
        ask_row_is_last,
    ),
    (
        "Search Palette > a query with no keyword matches selects the Ask row",
        ask_row_without_hits,
    ),
    (
        "Search Palette > Ctrl+F focuses the board search on the board view",
        find_on_the_board,
    ),
    (
        "Search Palette > Ctrl+F opens the palette on the backlog view",
        find_on_the_backlog,
    ),
    (
        "Search Palette > title bar Search button opens the palette",
        open_by_the_button,
    ),
    (
        "Search Palette > Escape with a task detail open underneath closes only the palette, not the task detail",
        escape_over_a_task,
    ),
    (
        "Search Palette > typing returns mocked hits across all kinds",
        all_kinds,
    ),
    (
        "Search Palette > forwards a raw #<number> ticket query through IPC unchanged",
        number_of_a_task,
    ),
    (
        "Search Palette > conversation hit renders in its own group and Enter opens the viewer",
        conversation_hit,
    ),
    (
        "Search Palette > a pure-semantic conversation hit shows the \"matched by meaning\" sparkle",
        hit_by_meaning,
    ),
    (
        "Search Palette > active conversation hit is badged Terminal and opens the task, not the viewer",
        live_conversation_hit,
    ),
    (
        "Search Palette > Enter on a task hit closes palette and opens detail dialog",
        task_hit,
    ),
    (
        "Search Palette > a cleared box shows no hit of the text before it",
        cleared_box,
    ),
    (
        "Search Palette > a search that fails says so, and the palette stops searching",
        failed_search,
    ),
    (
        "Search Palette > a hit whose task is gone opens no window",
        hit_of_a_deleted_task,
    ),
    (
        "Search Palette > a live conversation that belongs to no task opens the viewer, not a task",
        live_conversation_without_a_task,
    ),
    (
        "Search Palette > the Ask row goes to the Knowledge Graph's own window when it has one",
        ask_in_another_window,
    ),
    (
        "Search Palette > view toggle board->backlog->board does NOT re-steal board-search focus without new Ctrl+F",
        focus_is_not_taken_again,
    ),
    (
        "Search Palette > a failed cross-project switch leaves the palette open, clears the pending task id, and never leaks the sentinel",
        failed_switch,
    ),
]);

const PROJECT_ID: &str = "proj-search";
const OTHER_PROJECT_ID: &str = "proj-other";
const TASK_ID: &str = "task-search-1";
const TASK_TITLE: &str = "Task with auth in title";
const SESSION_ID: &str = "sess-search-1";
/// `PROJECT_NOT_FOUND_PREFIX`: how the core marks that a project is gone. It is for the page and never for the user.
const PROJECT_NOT_FOUND: &str = "PROJECT_NOT_FOUND:";

/// Opens the board with what `setup` puts into the core. All cases have twice the usual time, because each starts the app.
#[track_caller]
fn launch(setup: &Value) -> Page {
    set_timeout(30_000);
    let seed = include_str!("seeds/search_palette.js");
    let page = launch_seeded(&fill(seed, &[("SETUP", &setup.to_string())]));
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(15_000);
    page
}

/// A search that finds one of each kind. `is_live` says whether the agent of the conversation still runs, and `match_kind` how the
/// conversation was found.
#[track_caller]
fn launch_with_hits(is_live: bool, match_kind: &str) -> Page {
    let now = page_now();
    // Where the word "auth" is in the text.
    let hit = |kind: &str, snippet: &str, start: u32, more: Value| {
        let mut hit = json!({
            "kind": kind, "projectId": PROJECT_ID, "projectName": "Primary Project",
            "snippet": snippet, "matchStart": start, "matchEnd": start + 4,
        });
        let fields = hit.as_object_mut().expect("it is an object");
        fields.extend(more.as_object().expect("it is an object").clone());
        hit
    };
    let hits = [
        hit(
            "project",
            "Other Project",
            0,
            json!({
                "projectId": OTHER_PROJECT_ID, "projectName": "Other Project",
                "projectPath": "/mock/other", "location": "local", "matchEnd": 5,
            }),
        ),
        hit(
            "task",
            TASK_TITLE,
            10,
            json!({
                "taskId": TASK_ID, "displayId": 7, "taskTitle": TASK_TITLE, "archived": false,
                "snippetField": "title",
            }),
        ),
        hit(
            "backlog",
            "Investigate auth flow",
            12,
            json!({
                "backlogId": "backlog-1", "backlogTitle": "Investigate auth flow",
                "snippetField": "title",
            }),
        ),
        hit(
            "session_event",
            "Read: src/auth/login.ts",
            10,
            json!({
                "taskId": TASK_ID, "taskTitle": TASK_TITLE, "sessionId": SESSION_ID,
                "agentName": "Claude Code", "eventTs": now, "eventKey": format!("{SESSION_ID}-{now}"),
                "eventType": "tool_start",
            }),
        ),
        hit(
            "conversation",
            "We reworked the auth flow to refresh tokens",
            20,
            json!({
                "taskId": TASK_ID, "taskTitle": TASK_TITLE, "sessionId": SESSION_ID,
                "agentName": "Claude Code", "chunkId": 42, "turnUuid": "turn-uuid-abc",
                "turnKind": "assistant", "turnTs": now, "score": 0.9, "matchKind": match_kind,
                "sessionActive": is_live,
            }),
        ),
    ];
    launch(&json!({
        "projects": [
            { "id": PROJECT_ID, "name": "Primary Project", "path": "/mock/primary" },
            { "id": OTHER_PROJECT_ID, "name": "Other Project", "path": "/mock/other" },
        ],
        "tasks": [{ "id": TASK_ID, "title": TASK_TITLE }],
        "answers": {
            "searchHits": hits,
            "memoryStatus": { "indexingEnabled": true, "semantic": "disabled" },
        },
    }))
}

/// The usual one: found by a word, in a conversation that is over.
#[track_caller]
fn launch_usual() -> Page {
    launch_with_hits(false, "lexical")
}

/// A search that finds nothing. That is usual for a whole question.
#[track_caller]
fn launch_without_hits() -> Page {
    launch(&json!({
        "projects": [
            { "id": "proj-search-empty", "name": "Empty Search Project", "path": "/mock/empty-search" },
        ],
        "answers": { "searchHits": [] },
    }))
}

/// Waits until the page has drawn, and each animation that ends has ended. The bar that counts a toast down is not waited for.
#[track_caller]
pub fn drawn_and_settled(page: &Page) {
    page.evaluate(
        r#"async () => {
          const frames = () => new Promise((resolve) => {
            requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
          });
          await frames();
          await Promise.all(document.getAnimations()
            .filter((animation) => animation.playState === 'running'
              && Number.isFinite(Number(animation.effect?.getComputedTiming().endTime))
              && !animation.effect.target?.closest('[data-testid="toast"]'))
            .map((animation) => animation.finished.catch(() => undefined)));
          await frames();
        }"#,
    );
}

fn palette(page: &Page) -> Locator {
    page.get_by_test_id("search-palette")
}

fn ask_row(page: &Page) -> Locator {
    page.get_by_test_id("search-palette-ask")
}

/// The row of a hit of this kind.
fn row(page: &Page, kind: &str) -> Locator {
    page.locator(&format!("[data-result-kind=\"{kind}\"]"))
}

/// Opens the palette and types. The search starts when no letter came for a moment.
#[track_caller]
fn type_into_palette(page: &Page, words: &str) {
    page.press("Control+Shift+F");
    page.get_by_test_id("search-palette-input").fill(words);
}

/// The same, and waits for the list.
#[track_caller]
fn search(page: &Page, words: &str) {
    type_into_palette(page, words);
    expect(&page.get_by_test_id("search-palette-results"))
        .timeout(2_000)
        .to_be_visible();
}

/// The task and the conversation that the page has open.
#[track_caller]
fn opened(page: &Page) -> Value {
    page.evaluate(
        "() => {
          const state = window.__zustandStores?.session.getState();
          return [state?.detailTaskId ?? null, state?.conversationSessionId ?? null];
        }",
    )
}

fn open_and_close() {
    let page = launch_usual();
    expect(&palette(&page)).not().to_be_visible();
    page.press("Control+Shift+F");
    expect(&palette(&page)).to_be_visible();
    expect(&page.get_by_test_id("search-palette-input")).to_be_focused();
    // It looks for words only, so there is no choice of how.
    expect(&page.get_by_test_id("search-mode-toggle")).to_have_count(0);
    page.press("Escape");
    expect(&palette(&page)).not().to_be_visible();
}

/// The search by meaning is that of the Knowledge Graph. Its model takes long to load, so nothing here may start it.
fn never_warms_the_model() {
    let page = launch_usual();
    page.evaluate(
        "async () => {
          await window.electronAPI.config.set({ knowledgeGraph: { indexingEnabled: true, enabled: true } });
          await window.__zustandStores?.config.getState().loadConfig();
        }",
    );
    page.press("Control+Shift+F");
    expect(&palette(&page)).to_be_visible();
    page.get_by_test_id("search-palette-input").fill("auth");
    expect(&page.get_by_test_id("search-palette-results"))
        .timeout(2_000)
        .to_be_visible();
    let warmed = page.evaluate("() => (window.__mockMemoryPrewarmCalls ?? []).length");
    assert_eq!(warmed, 0);
    poll(|| page.evaluate("() => window.__mockLastSearchRequest?.mode ?? null")).to_be("keyword");
}

fn ask_row_is_last() {
    let page = launch_usual();
    search(&page, "auth");
    let ask = ask_row(&page);
    expect(&ask).to_contain_text("Ask the Knowledge Graph: \"auth\"");
    // The first hit is chosen.
    expect(&ask).to_have_attribute("aria-selected", "false");
    for _ in 0..page.get_by_test_id("search-palette-result").count() {
        page.press("ArrowDown");
    }
    expect(&ask).to_have_attribute("aria-selected", "true");
}

fn ask_row_without_hits() {
    let page = launch_without_hits();
    type_into_palette(&page, "how many adapters did we add");
    expect(&page.get_by_test_id("search-no-matches"))
        .to_contain_text("No keyword matches in this project.");
    expect(&ask_row(&page)).to_have_attribute("aria-selected", "true");
}

/// Presses Ctrl+F while no field has the focus.
#[track_caller]
fn find_from_the_page(page: &Page) {
    page.locator("body").click();
    page.press("Control+f");
}

fn find_on_the_board() {
    let page = launch_usual();
    find_from_the_page(&page);
    expect(&page.get_by_test_id("board-search")).to_be_focused();
    expect(&palette(&page)).not().to_be_visible();
}

/// The backlog has no search field of the board.
fn find_on_the_backlog() {
    let page = launch_usual();
    page.get_by_test_id("view-toggle-backlog").click();
    find_from_the_page(&page);
    expect(&palette(&page)).to_be_visible();
}

fn open_by_the_button() {
    let page = launch_usual();
    let button = page.get_by_test_id("open-search-button");
    expect(&button).to_be_visible();
    button.click();
    expect(&palette(&page)).to_be_visible();
}

/// One Escape closes one thing, the one on top.
fn escape_over_a_task() {
    // Its agent runs, so a click on the card opens the window and no form.
    let page = launch(&json!({
        "projects": [
            { "id": "proj-search-escape", "name": "Escape Stacking Project", "path": "/mock/escape-stacking" },
        ],
        "tasks": [{
            "id": "task-escape-1", "title": "Escape stacking task", "agent": "claude",
            "session_id": "sess-escape-1",
        }],
        "sessions": [{
            "id": "sess-escape-1", "taskId": "task-escape-1", "projectId": "proj-search-escape",
            "cwd": "/mock/escape-stacking",
        }],
    }));
    let detail = page.get_by_test_id("task-detail-dialog");
    page.locator("text=Escape stacking task").first().click();
    expect(&detail).to_be_visible();
    page.press("Control+Shift+F");
    expect(&palette(&page)).to_be_visible();

    page.press("Escape");
    expect(&palette(&page)).not().to_be_visible();
    let_any_close_finish(&page);
    expect(&detail).to_be_visible();
    page.press("Escape");
    expect(&detail).not().to_be_visible();
}

fn all_kinds() {
    let page = launch_usual();
    search(&page, "auth");
    expect(&page.get_by_test_id("search-palette-result")).to_have_count(5);
    for kind in [
        "project",
        "task",
        "backlog",
        "conversation",
        "session_event",
    ] {
        expect(&row(&page, kind)).to_have_count(1);
    }
}

/// The core knows a number by its sign, so the sign has to get there.
fn number_of_a_task() {
    let page = launch_usual();
    type_into_palette(&page, "#42");
    poll(|| page.evaluate("() => window.__mockLastSearchRequest?.query")).to_be("#42");
}

fn conversation_hit() {
    let page = launch_usual();
    search(&page, "auth");
    let heading = page
        .locator(r#"[data-testid="search-palette-results"] > li"#)
        .having_text("Conversations");
    expect(&heading).to_be_visible();

    // The row has the title of the task and little else: no name of the agent, no sign for a hit by meaning, no word for who spoke.
    let conversation = row(&page, "conversation");
    expect(&conversation).to_contain_text(TASK_TITLE);
    expect(&conversation).not().to_contain_text("Claude Code");
    expect(&conversation.locator(r#"[aria-label="Matched by meaning"]"#)).to_have_count(0);
    expect(&conversation).not().to_contain_text("Agent");

    conversation.click();
    expect(&palette(&page)).not().to_be_visible();
    poll(|| opened(&page)[1].clone()).to_be(SESSION_ID);
    expect(&page.get_by_test_id("conversation-window")).to_be_visible();
}

/// Such a hit has no marked word, so a sign says why it is there.
fn hit_by_meaning() {
    let page = launch_with_hits(false, "semantic");
    search(&page, "auth");
    let sign = row(&page, "conversation").locator(r#"[aria-label="Matched by meaning"]"#);
    expect(&sign).to_be_visible();
}

fn live_conversation_hit() {
    let page = launch_with_hits(true, "lexical");
    search(&page, "auth");
    let conversation = row(&page, "conversation");
    expect(&conversation).to_contain_text("Terminal");
    expect(&conversation).not().to_contain_text("History");

    conversation.click();
    expect(&palette(&page)).not().to_be_visible();
    poll(|| opened(&page)).to_be(json!([TASK_ID, null]));
    expect(&page.get_by_test_id("conversation-window"))
        .not()
        .to_be_visible();
}

fn task_hit() {
    let page = launch_usual();
    search(&page, "auth");
    // The project comes first, then the task.
    page.press("ArrowDown");
    page.press("Enter");
    expect(&palette(&page)).not().to_be_visible();
    expect(&page.locator(&format!("text={TASK_TITLE}")).first()).to_be_visible();
}

fn cleared_box() {
    let page = launch_usual();
    type_into_palette(&page, "auth");
    let hits = page.get_by_test_id("search-palette-result");
    expect(&hits).to_have_count(5);
    page.get_by_test_id("search-palette-input").fill("");
    expect(&hits).to_have_count(0);
    expect(&ask_row(&page)).to_have_count(0);
    expect(&palette(&page)).to_contain_text("Type to find by title, description, or tool call.");
}

fn failed_search() {
    let page = launch_usual();
    page.evaluate(
        "() => {
          window.electronAPI.search.everything = () => Promise.reject(new Error('The index is locked'));
        }",
    );
    type_into_palette(&page, "auth");
    let toast = page.get_by_test_id("toast").having_text("Search failed");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("The index is locked.");
    expect(&page.get_by_test_id("search-no-matches")).to_be_visible();
    expect(&page.get_by_test_id("search-searching")).to_have_count(0);
    expect(&palette(&page).locator(".animate-spin")).to_have_count(0);
}

fn hit_of_a_deleted_task() {
    let page = launch_usual();
    // Somebody deleted the task after the index had read it.
    page.evaluate(
        "() => {
          const search = window.electronAPI.search.everything;
          window.electronAPI.search.everything = async (request) => (await search(request))
            .filter((hit) => hit.kind === 'task')
            .map((hit) => ({ ...hit, taskId: 'task-deleted' }));
        }",
    );
    type_into_palette(&page, "auth");
    row(&page, "task").click();
    expect(&palette(&page)).to_have_count(0);
    poll(|| opened(&page)[0].clone()).to_be("task-deleted");
    drawn_and_settled(&page);
    let detail = page.get_by_test_id("task-detail-dialog");
    expect(&page.locator(r#"[data-testid^="window-frame-"]"#)).to_have_count(0);
    expect(&detail).to_have_count(0);

    // The board can still be used, and a task that is there opens.
    page.locator(&format!("[data-task-id=\"{TASK_ID}\"]"))
        .click();
    expect(&detail).to_be_visible();
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}

fn live_conversation_without_a_task() {
    let page = launch_with_hits(true, "lexical");
    page.evaluate(
        "() => {
          const search = window.electronAPI.search.everything;
          window.electronAPI.search.everything = async (request) => (await search(request))
            .map((hit) => (hit.kind === 'conversation' ? { ...hit, taskId: null, taskTitle: null } : hit));
        }",
    );
    type_into_palette(&page, "auth");
    row(&page, "conversation").click();
    expect(&page.get_by_test_id("conversation-window")).to_be_visible();
    assert_eq!(opened(&page), json!([null, SESSION_ID]));
    expect(&page.get_by_test_id("task-detail-dialog")).to_have_count(0);
}

fn ask_in_another_window() {
    let page = launch_without_hits();
    let calls = || {
        page.evaluate(
            "() => window.__mockPopOut.getCalls()
              .filter((call) => call.kind === 'knowledge-graph').map((call) => call.type)",
        )
    };
    page.evaluate("() => { window.__mockFirePopOutChanged(['knowledge-graph']); }");
    assert_eq!(calls(), json!([]));
    type_into_palette(&page, "how many adapters did we add");
    expect(&ask_row(&page)).to_have_attribute("aria-selected", "true");
    page.press("Enter");
    expect(&palette(&page)).to_have_count(0);
    poll(calls).to_be(json!(["focus"]));
    drawn_and_settled(&page);
    expect(&page.get_by_test_id("knowledge-graph-page")).to_have_count(0);
}

/// Ctrl+F tells the board's search field to take the focus. A board that is drawn again finds that word still there, and may not
/// follow it a second time.
fn focus_is_not_taken_again() {
    let page = launch_usual();
    let field = page.get_by_test_id("board-search");
    find_from_the_page(&page);
    expect(&field).to_be_focused();
    page.locator("body").click();
    expect(&field).not().to_be_focused();

    page.get_by_test_id("view-toggle-backlog").click();
    expect(&page.get_by_test_id("backlog-view")).to_be_visible();
    page.get_by_test_id("view-toggle-board").click();
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(5_000);
    // The focus would come as the board is drawn.
    drawn_and_settled(&page);
    expect(&field).not().to_be_focused();

    find_from_the_page(&page);
    expect(&field).to_be_focused();
}

fn failed_switch() {
    let (current, target) = ("proj-cross-current", "proj-cross-target");
    let page = launch(&json!({
        "projects": [
            { "id": current, "name": "Current Project", "path": "/mock/cross-current" },
            { "id": target, "name": "Target Project", "path": "/mock/cross-target" },
        ],
        "answers": {
            "searchHits": [{
                "kind": "task", "projectId": target, "projectName": "Target Project",
                "taskId": "task-cross-1", "displayId": 3, "taskTitle": "Cross-project task hit",
                "archived": false, "snippetField": "title", "snippet": "Cross-project task hit",
                "matchStart": 0, "matchEnd": 5,
            }],
        },
    }));
    // The project is gone, and also from the list that the page then asks for. With it there the toast would have other words.
    page.evaluate_with(
        "({ prefix, currentId }) => {
          const { projects } = window.electronAPI;
          projects.open = async (id) => {
            throw new Error(`Error invoking remote method 'project:open': Error: ${prefix}${id}`);
          };
          projects.list = async () => {
            const now = new Date().toISOString();
            return [{
              id: currentId, name: 'Current Project', path: '/mock/cross-current', github_url: null,
              default_agent: 'claude', default_model: null, default_effort: null, group_id: null,
              position: 0, last_opened: now, created_at: now,
            }];
          };
        }",
        json!({ "prefix": PROJECT_NOT_FOUND, "currentId": current }),
    );
    search(&page, "cross");
    expect(&row(&page, "task")).to_be_visible();
    row(&page, "task").click();

    let toast = page
        .get_by_test_id("toast")
        .having_text("Project not available");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text("The list has been refreshed.");
    assert_eq!(toast_count_right_now(&page, PROJECT_NOT_FOUND), 0);

    // A palette that closes comes with the toast and plays an animation, so this looks after that.
    drawn_and_settled(&page);
    expect(&palette(&page)).to_be_visible();
    // The task to open is kept before the switch. Left there, it would open with the next switch to that project.
    poll(|| {
        page.evaluate("() => window.__zustandStores?.session.getState()._pendingOpenTaskId ?? null")
    })
    .to_be(Value::Null);
    assert_eq!(unexpected_errors(), Vec::<String>::new());
}
