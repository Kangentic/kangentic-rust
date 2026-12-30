//! The window that shows the conversation of a task: each kind of row, the turn that a search found, the banners and the empty words, what
//! is copied, a conversation that grows while one reads it, and wide content that stays inside.
use serde_json::{Value, json};

use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;

pub mod conversations;
use conversations::{
    CLIPBOARD, ask_for, clipboard, expect_some, highlight, row, scroll_to_turn, seeded,
};

pub const FILE: File = File::free(&[
    (
        "Conversation Viewer > renders every row kind and scrolls to the matched turn via the palette",
        every_kind_of_row,
    ),
    (
        "Conversation Viewer > a file-edit tool renders a colorized diff of old vs new",
        diff_of_an_edit,
    ),
    (
        "Conversation Viewer > a presented plan renders as an open Plan card, tagged with who approved it",
        plan_cards,
    ),
    (
        "Conversation Viewer > the conversation always spans a task's entire lifecycle, regardless of which of its sessions is opened",
        whole_life_of_a_task,
    ),
    (
        "Conversation Viewer > a session divider reads in the display language, and an unknown divider text renders as it arrived",
        dividers_in_chinese,
    ),
    (
        "Conversation Viewer > degraded banner shows when content comes from the index fallback",
        degraded,
    ),
    (
        "Conversation Viewer > a calm banner, not the amber one, names the agent when the conversation is read from the archive",
        archived,
    ),
    (
        "Conversation Viewer > a degraded conversation that also names an archived agent shows only the amber banner, never the calm archive one",
        degraded_and_archived,
    ),
    (
        "Conversation Viewer > empty states explain each unavailable reason",
        empty,
    ),
    (
        "Conversation Viewer > title-bar copy button copies the whole transcript as Markdown",
        copies_all,
    ),
    (
        "Conversation Viewer > title-bar \"Open task\" button opens the task detail for the transcript's task",
        opens_the_task,
    ),
    (
        "Conversation Viewer > every assistant turn shows its own role badge, and a tool-only turn's message copy button includes the tool call",
        copies_a_tool_call,
    ),
    (
        "Conversation Viewer > hovering one message reveals only its own copy icon, not every message in the window",
        one_copy_icon,
    ),
    (
        "Conversation Viewer > selecting text across a heading and paragraph copies without trailing blank lines",
        copies_a_selection,
    ),
    (
        "Conversation Viewer > a mousedown on conversation message text is excluded from the terminal-focus handler, but a task-detail window's chrome still gets it",
        press_on_a_text,
    ),
    (
        "Conversation Viewer > normal-size icon-only header button renders the compact ~36x30 square; small-size renders the tighter ~26x22 variant",
        sizes_of_buttons,
    ),
    (
        "Conversation Viewer > live-polling continues past the anchor session going suspended, once a new session for the same task is live",
        follows_the_next_agent,
    ),
    (
        "Conversation Viewer > a live poll reporting { unchanged: true } (the IPC revision short-circuit) leaves the rendered content untouched across several ticks",
        nothing_new,
    ),
    (
        "Conversation Viewer > a live poll answered with a delta appends the new turn and keeps the rows it already drew",
        only_what_is_new,
    ),
    (
        "Conversation Viewer > a turn that comes between two others in a live conversation moves the later one down, and no row covers another",
        turn_in_between,
    ),
    (
        "Conversation Viewer > a duplicate uuid in the transcript is rendered once, not piled up as a stale overlapping row",
        one_id_twice,
    ),
    (
        "Conversation Viewer > a search hit that anchors on a leading slash-command turn scrolls to the content after it, not the command",
        goes_past_a_command,
    ),
    (
        "Conversation Viewer > a wide markdown table is contained in its own scroll block, and a long unbreakable word wraps, instead of overflowing the panel",
        wide_content,
    ),
]);

const TITLE: &str = "Wire the auth flow";
/// The first of the two sessions that the task had.
const OLDER: &str = "session-older";
/// The page asks for news every two and a half seconds, so each new answer may take a few of these.
const NEXT_ANSWER: u64 = 8_000;

fn board() -> OneAgent {
    OneAgent {
        task: json!({ "agent": null, "title": TITLE }),
        ..seeded(include_str!("seeds/conversation_viewer.js"))
    }
}

/// Opens the conversation of a session.
#[track_caller]
fn show(page: &Page, session: &str) {
    ask_for(page, session, &Value::Null);
    expect(&page.get_by_test_id("conversation-window")).to_be_visible();
}

#[track_caller]
fn open(session: &str) -> Page {
    let page = board().launch();
    show(&page, session);
    page
}

/// The same, where the test may read what was copied.
#[track_caller]
fn open_to_copy(session: &str) -> Page {
    let page = OneAgent {
        permissions: CLIPBOARD,
        ..board()
    }
    .launch();
    show(&page, session);
    page
}

/// Opens the conversation of a task whose first agent is paused and whose second one runs.
#[track_caller]
fn open_live() -> Page {
    let page = seeded(include_str!("seeds/conversation_viewer_live.js")).launch();
    show(&page, "session-paused");
    expect(&page.get_by_text("LIVESWITCH_INITIAL_TEXT")).to_be_visible();
    page
}

#[track_caller]
fn close(page: &Page) {
    page.get_by_test_id("conversation-close").click();
    expect(&page.get_by_test_id("conversation-window")).to_have_count(0);
}

fn every_kind_of_row() {
    let page = board().launch();
    // By the search, because its result names the turn too.
    page.press("Control+Shift+F");
    page.get_by_test_id("search-palette-input").fill("auth");
    expect(&page.get_by_test_id("search-palette-results"))
        .timeout(2_000)
        .to_be_visible();
    page.locator(r#"[data-result-kind="conversation"]"#).click();
    expect(&page.get_by_test_id("conversation-window")).to_be_visible();
    expect(&page.get_by_test_id("conversation-view")).to_be_visible();

    // First, because the light goes out after a second and a half.
    expect_some(&highlight(&page, "turn-assistant"));
    expect(&page.get_by_test_id("conversation-title")).to_contain_text(TITLE);

    expect(&page.get_by_test_id("conversation-row-user").first()).to_be_visible();
    expect(&page.get_by_text("USER_QUESTION_ALPHA")).to_be_visible();
    expect(&page.get_by_test_id("conversation-row-assistant")).to_be_visible();
    expect(&page.get_by_text("ASSISTANT_TEXT_ALPHA")).to_be_visible();
    expect(&page.get_by_test_id("conversation-row-system").first()).to_be_visible();
    // The result of a call that is not there has a row of its own.
    expect(&page.get_by_test_id("conversation-row-tool-result")).to_be_visible();

    // Thoughts and tools are folded until somebody opens them.
    let thought = page.get_by_text("INNER_THOUGHT_ALPHA");
    expect(&thought).to_have_count(0);
    page.get_by_test_id("conversation-thinking-toggle")
        .first()
        .click();
    expect(&thought).to_be_visible();
    let result = page.get_by_text("TOOL_RESULT_BODY_ALPHA");
    expect(&result).to_have_count(0);
    page.get_by_test_id("conversation-tool-toggle")
        .first()
        .click();
    expect(&result).to_be_visible();
}

fn diff_of_an_edit() {
    let page = open(OLDER);
    let card = page
        .get_by_test_id("conversation-tool-card")
        .having_text("greet.ts");
    expect(&card).to_be_visible();
    card.get_by_test_id("conversation-tool-toggle").click();

    let diff = card.get_by_test_id("conversation-diff");
    expect(&diff).to_be_visible();
    expect(&diff).to_contain_text("const value = 1;");
    expect(&diff).to_contain_text("const value = 2;");
}

fn plan_cards() {
    let page = open("session-plan");
    let cards = page.get_by_test_id("conversation-plan-card");
    expect(&cards).to_have_count(2);
    // It is open, and reads as a text and not as what the tool was called with.
    let (first, second) = (cards.nth(0), cards.nth(1));
    let body = first.get_by_test_id("conversation-plan-body");
    expect(&body).to_be_visible();
    expect(&first.get_by_role(&Role::named("heading", "Context"))).to_be_visible();
    expect(&first.get_by_text("PLAN_STEP_ALPHA")).to_be_visible();
    expect(&second).not().to_contain_text("planFilePath");
    expect(&first.get_by_test_id("conversation-plan-approval"))
        .to_have_text("Approved automatically");
    expect(&second.get_by_test_id("conversation-plan-approval")).to_have_text("Approved by you");
    // Neither has the card of an ordinary tool.
    expect(&page.get_by_test_id("conversation-tool-card")).to_have_count(0);

    first.get_by_test_id("conversation-plan-toggle").click();
    expect(&body).to_have_count(0);
}

fn whole_life_of_a_task() {
    let page = open(OLDER);
    expect(&page.get_by_text("USER_QUESTION_ALPHA")).to_be_visible();
    expect(&page.get_by_text("USER_QUESTION_BRAVO")).to_be_visible();
    // A line stands between the two sessions, and nothing offers to choose one of them.
    expect(&page.get_by_text("New session")).to_be_visible();
    expect(&page.get_by_test_id("conversation-session-picker")).to_have_count(0);
}

fn dividers_in_chinese() {
    let page = OneAgent {
        config: json!({ "displayLanguage": "zh-CN" }),
        ..seeded(include_str!("seeds/conversation_viewer_dividers.js"))
    }
    .launch();
    show(&page, "session-dividers");
    let dividers = page.get_by_test_id("conversation-row-system");
    expect(&dividers).to_have_count(5);
    // Any Chinese will do, so a better translation breaks nothing here.
    for place in 0..4 {
        expect(&dividers.nth(place)).to_have_text(pattern("[\\u4e00-\\u9fff]", ""));
    }
    // Aider's has the time at which it began.
    expect(&dividers.nth(3)).to_have_text(pattern("2026-01-02 03:04:05", ""));
    expect(&dividers.nth(4)).to_have_text("Route changed to the review lane");
}

fn degraded() {
    let page = open("session-degraded");
    expect(&page.get_by_test_id("conversation-degraded-banner")).to_be_visible();
    expect(&page.get_by_text("DEGRADED_TEXT")).to_be_visible();
    expect(&page.get_by_test_id("conversation-archive-banner")).to_have_count(0);
}

fn archived() {
    let page = open("session-archived");
    let banner = page.get_by_test_id("conversation-archive-banner");
    expect(&banner).to_be_visible();
    expect(&banner)
        .to_have_text("Claude Code deleted the original file. Showing Kangentic's saved copy.");
    expect(&page.get_by_test_id("conversation-degraded-banner")).to_have_count(0);
    // The saved copy still knows which part was a tool.
    expect(&page.get_by_text("ARCHIVED_QUESTION")).to_be_visible();
    expect(&page.get_by_test_id("conversation-tool-toggle").first()).to_be_visible();
}

fn degraded_and_archived() {
    let page = open("session-degraded-archived");
    expect(&page.get_by_test_id("conversation-degraded-banner")).to_be_visible();
    expect(&page.get_by_text("DEGRADED_ARCHIVED_TEXT")).to_be_visible();
    expect(&page.get_by_test_id("conversation-archive-banner")).to_have_count(0);
}

fn empty() {
    let page = board().launch();
    for (session, words) in [
        (
            "session-unsupported",
            "Structured transcripts aren't available for this agent.",
        ),
        (
            "session-unwritten",
            "This session's history hasn't been written yet.",
        ),
        ("session-missing", "The transcript file no longer exists."),
    ] {
        show(&page, session);
        expect(&page.get_by_test_id("conversation-empty")).to_contain_text(words);
        close(&page);
    }
}

fn copies_all() {
    let page = open_to_copy(OLDER);
    expect(&page.get_by_text("USER_QUESTION_ALPHA")).to_be_visible();
    let copy = page.get_by_test_id("conversation-copy-markdown-button");
    copy.click();
    let copied = clipboard(&page);
    assert!(copied.contains("USER_QUESTION_ALPHA"), "{copied}");
    assert!(copied.contains("ASSISTANT_TEXT_ALPHA"), "{copied}");
    expect(&copy.locator(".lucide-check")).to_be_visible();
}

fn opens_the_task() {
    let page = open(OLDER);
    expect(&page.get_by_text("USER_QUESTION_ALPHA")).to_be_visible();
    page.get_by_test_id("conversation-open-task-button").click();
    expect(&page.get_by_test_id("task-detail-dialog")).to_be_visible();
}

fn copies_a_tool_call() {
    let page = open_to_copy("session-consecutive");
    let rows = page.get_by_test_id("conversation-row-assistant");
    expect(&rows).to_have_count(2);
    expect(&rows.get_by_text("Claude Code")).to_have_count(2);
    // The button of the message is the only one. The card in it has none.
    expect(&page.get_by_test_id("conversation-tool-copy")).to_have_count(0);

    // The turn has no text, so what is copied is the call.
    rows.nth(1)
        .get_by_test_id("conversation-message-copy")
        .click();
    let copied = clipboard(&page);
    assert!(copied.contains("**Tool:** `Read`"), "{copied}");
    assert!(copied.contains("README.md"), "{copied}");
}

fn one_copy_icon() {
    let page = open("session-consecutive");
    let rows = page.get_by_test_id("conversation-row-assistant");
    expect(&rows).to_have_count(2);
    let (first, second) = (rows.nth(0), rows.nth(1));
    // The mouse is over the window too, which must not show the icon of every message.
    first.hover();
    expect(&first.get_by_test_id("conversation-message-copy")).to_have_css("opacity", "1");
    expect(&second.get_by_test_id("conversation-message-copy")).to_have_css("opacity", "0");
}

fn copies_a_selection() {
    let page = open_to_copy("session-paragraphs");
    expect(&page.get_by_text("PARAGRAPH_BODY_ALPHA")).to_be_visible();
    // The browser ends each block with empty lines, and a selection over two blocks has them at its end.
    page.evaluate(
        r#"() => {
          const view = document.querySelector('[data-testid="conversation-view"]');
          const range = document.createRange();
          range.setStartBefore(view.querySelector('h2'));
          range.setEndAfter(view.querySelector('p'));
          const selection = window.getSelection();
          selection.removeAllRanges();
          selection.addRange(range);
        }"#,
    );
    page.press("Control+c");

    let copied = clipboard(&page);
    assert!(copied.contains("HEADING_ALPHA"), "{copied:?}");
    assert!(copied.contains("PARAGRAPH_BODY_ALPHA."), "{copied:?}");
    assert!(!copied.contains("\n\n\n"), "{copied:?}");
    assert_eq!(copied, copied.trim());
}

/// Whether the app keeps the browser from doing what a press of the mouse does there, such as to begin a selection.
#[track_caller]
fn is_press_taken(page: &Page, selector: &str) -> bool {
    page.read(
        "(selector) => {
          const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
          document.querySelector(selector).dispatchEvent(press);
          return press.defaultPrevented;
        }",
        selector,
    )
}

fn press_on_a_text() {
    let page = open(OLDER);
    expect(&page.get_by_text("USER_QUESTION_ALPHA")).to_be_visible();
    // A window takes a press on its background, to give its terminal the keyboard. A conversation has no terminal, and its text is
    // there to be selected.
    assert!(!is_press_taken(
        &page,
        r#"[data-testid="conversation-view"] p"#
    ));

    page.get_by_test_id("conversation-open-task-button").click();
    page.get_by_test_id("task-detail-dialog")
        .wait_visible(3_000);
    assert!(is_press_taken(
        &page,
        r#"[data-testid="task-detail-titlebar"]"#
    ));
}

fn sizes_of_buttons() {
    let page = open(OLDER);
    expect(&page.get_by_text("USER_QUESTION_ALPHA")).to_be_visible();
    // They are 36 by 30 and 26 by 22, and a font of another system makes them a little different.
    let normal = page
        .get_by_test_id("conversation-copy-markdown-button")
        .try_bounding_box();
    let normal = present(normal, "button in the title bar");
    assert!(normal.width > 30.0);
    assert!(normal.width < 44.0);
    assert!(normal.height > 24.0);
    assert!(normal.height < 36.0);
    close(&page);

    show(&page, "session-consecutive");
    let small = page
        .get_by_test_id("conversation-message-copy")
        .first()
        .try_bounding_box();
    let small = present(small, "button of a message");
    assert!(small.width > 20.0);
    assert!(small.width < 32.0);
    assert!(small.height > 16.0);
    assert!(small.height < 28.0);
    assert!(small.width < normal.width);
    assert!(small.height < normal.height);
}

fn follows_the_next_agent() {
    let page = open_live();
    // The session that was asked for stays paused. That the task has another one that runs is why the page goes on asking.
    page.evaluate(
        "() => {
          const { user } = window.__turns;
          window.__answerConversation('session-paused', window.__liveConversation('suspended', [
            user('turn-live', Date.now(), 'LIVESWITCH_INITIAL_TEXT'),
            user('turn-new', Date.now(), 'LIVESWITCH_NEW_SESSION_TEXT'),
          ]));
        }",
    );
    expect(&page.get_by_text("LIVESWITCH_NEW_SESSION_TEXT"))
        .timeout(10_000)
        .to_be_visible();
}

fn nothing_new() {
    let page = open_live();
    page.evaluate(
        "() => {
          const turn = window.__turns.user('turn-live', Date.now(), 'LIVESWITCH_INITIAL_TEXT');
          window.__answerConversation(
            'session-paused',
            window.__liveConversation('suspended', [turn], { revision: 7 }),
            { unchanged: true, revision: 7 },
          );
        }",
    );
    poll(|| page.read::<usize>("() => window.__knownRevisions.length", ()))
        .timeout(12_000)
        .until(|count| *count >= 3);
    expect(&page.get_by_text("LIVESWITCH_INITIAL_TEXT")).to_be_visible();
    expect(&page.get_by_test_id("conversation-view")).to_be_visible();
}

fn only_what_is_new() {
    let page = open_live();
    // The whole conversation, then one turn more, then nothing new.
    page.evaluate(
        "() => {
          const { user, assistant } = window.__turns;
          const now = Date.now();
          window.__answerConversation(
            'session-paused',
            window.__liveConversation('running', [user('turn-one', now, 'DELTA_FIRST_TURN')], { revision: 7 }),
            window.__liveConversation('running', null, {
              delta: true, baseRevision: 7, revision: 8, length: 2,
              upserts: [[1, assistant('turn-two', now + 1, 'DELTA_SECOND_TURN')]],
            }),
            { unchanged: true, revision: 8 },
          );
        }",
    );
    let first = page.get_by_text("DELTA_FIRST_TURN");
    expect(&first).timeout(NEXT_ANSWER).to_be_visible();
    first.evaluate("(element) => { window.__firstTurn = element; }");
    expect(&page.get_by_text("DELTA_SECOND_TURN"))
        .timeout(NEXT_ANSWER)
        .to_be_visible();
    // It is still the same element, and no new one with the same words.
    assert_eq!(
        page.evaluate("() => window.__firstTurn.isConnected"),
        json!(true)
    );
    expect(&first).to_be_visible();
    // With each question the page says what it has.
    poll(|| page.evaluate("() => window.__knownRevisions.slice(1, 3)"))
        .timeout(12_000)
        .to_be(json!([7, 8]));
}

fn turn_in_between() {
    let page = open_live();
    page.evaluate(
        r"() => {
          const { user, assistant } = window.__turns;
          const now = Date.now();
          const first = user('middle-first', now, 'MIDDLE_FIRST');
          const last = user('middle-last', now + 2, 'MIDDLE_LAST');
          const paragraphs = Array.from({ length: 12 }, (_, index) => `MIDDLE_TALL paragraph ${index}`);
          window.__answerConversation(
            'session-paused',
            window.__liveConversation('running', [first, last], { revision: 7 }),
            window.__liveConversation('running', null, {
              delta: true, baseRevision: 7, revision: 8, length: 3,
              upserts: [[1, assistant('middle-tall', now + 1, paragraphs.join('\n\n'))], [2, last]],
            }),
            { unchanged: true, revision: 8 },
          );
        }",
    );
    // The page has measured both turns before the third comes between them.
    expect(&row(&page, "middle-last"))
        .timeout(NEXT_ANSWER)
        .to_be_visible();
    expect(&page.get_by_text("MIDDLE_TALL paragraph 11"))
        .timeout(NEXT_ANSWER)
        .to_be_visible();

    // The upper and the lower edge of each.
    let edges = || -> Vec<Option<(f64, f64)>> {
        page.read(
            r#"() => ['middle-first', 'middle-tall', 'middle-last'].map((turn) => {
              const box = document.querySelector(`[data-turn-uuid="${turn}"]`)?.getBoundingClientRect();
              return box ? [box.top, box.bottom] : null;
            })"#,
            (),
        )
    };
    poll(edges).until(|edges| {
        matches!(edges[..], [Some(first), Some(tall), Some(last)]
            if tall.0 >= first.1 - 1.0 && last.0 >= tall.1 - 1.0)
    });
}

fn one_id_twice() {
    let page = open("session-twice");
    expect(&page.get_by_test_id("conversation-view")).to_be_visible();
    expect(&page.get_by_text("DUPUUID_MIDDLE")).to_be_visible();
    // Two rows of one id would be drawn on top of each other. The first one stays.
    expect(&row(&page, "turn-shared")).to_have_count(1);
    expect(&page.get_by_text("DUPUUID_FIRST")).to_be_visible();
    expect(&page.get_by_text("DUPUUID_REPLAY")).to_have_count(0);
}

fn goes_past_a_command() {
    let page = open("session-command");
    expect(&page.get_by_text("CMDANCHOR_CONTENT")).to_be_visible();
    // The search names the first turn of the part it found. When that is only a command, the match is in what follows.
    scroll_to_turn(&page, "turn-command");
    expect_some(&highlight(&page, "turn-after-command"));
    expect(&highlight(&page, "turn-command")).to_have_count(0);
}

/// How much wider the content is than the element that shows it.
#[track_caller]
fn hidden_width(element: &Locator) -> f64 {
    let hidden = element.evaluate("(element) => element.scrollWidth - element.clientWidth");
    hidden.as_f64().expect("a number of pixels")
}

fn wide_content() {
    let page = open("session-wide");
    expect(&page.get_by_text("WidetableUnbreakableToken")).to_be_visible();
    // As narrow as beside a terminal.
    page.evaluate(
        "() => {
          const state = window.__zustandStores.window.getState();
          const conversation = Object.values(state.windows).find((one) => one.kind === 'conversation');
          state.setGeometry(conversation.id, { x: 0.05, y: 0.05, w: 0.25, h: 0.8 });
        }",
    );
    let turn = row(&page, "turn-wide");
    expect(&turn).to_be_visible();
    // Neither the conversation nor the row is wider than the window. Two pixels are for rounding.
    let view = page.get_by_test_id("conversation-view");
    poll(|| hidden_width(&view)).until(|hidden| *hidden <= 2.0);
    poll(|| hidden_width(&turn)).until(|hidden| *hidden <= 2.0);
    // The table scrolls in a box of its own.
    let table = page.locator(".md-table-scroll").first();
    expect(&table).to_be_visible();
    poll(|| hidden_width(&table)).until(|hidden| *hidden > 0.0);
}
