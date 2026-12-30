//! What is in the panel: the list of earlier conversations, the offer to start one, and what a terminal has around it, such as its bar, its
//! Stop and its branch. Also what the user is told when the core starts no terminal.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{App, IN_BACKGROUND, MULTI, RESTORE, Setup, refusal, restored_terminal};
use crate::app::{mark_first_output, settle_frames};
use crate::board::toast_count_right_now;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::layout_change::read_terminal_trace;
use crate::locator::{Button, Click, Find, Locator, Role, pattern};
use crate::page::console_errors;
use crate::steps::set_timeout;
use crate::values::assert_matches;

const EARLIER: &str = "proj-earlier";
const OTHER: &str = "proj-landed-start-other";
/// The first two sessions of `Setup::numbered`.
const FIRST: &str = "multi-transient-1";
const SECOND: &str = "multi-transient-2";
/// The session of the task in `Setup::with_agent`.
const TASK_SESSION: &str = "sess-task-1";
const SOON: u64 = 3_000;
const LONG: u64 = 8_000;
/// Frames in which one more start would go out, or one more window would come, if there were one.
pub const LATE: u32 = 20;

const IS_OPEN_ELSEWHERE: &str = "That conversation is already open in another terminal.";
const RENAMES: &str = "() => window.__mockRenameCommandTerminalHistoryCalls";
/// Sets the conversations of a project that have ended, the newest first and an hour apart.
const HISTORY: &str = "([project, conversations]) => {
  window.__mockCommandTerminalHistory = { [project]: conversations.map((one, place) => ({
    agentName: 'claude', label: null, firstPrompt: null,
    endedAt: new Date(Date.now() - (place + 1) * 3_600_000).toISOString(), ...one,
  })) };
}";
/// No terminal ever starts, and nobody hears why.
pub const NEVER_STARTS: &str =
    "window.electronAPI.sessions.spawnTransient = () => new Promise(() => {});";
/// As many terminals start as this says, and the core refuses each one after them.
const REFUSES_AFTER: &str = "([count, words]) => {
  const { sessions } = window.electronAPI;
  const start = sessions.spawnTransient;
  let asked = 0;
  sessions.spawnTransient = (input) => {
    asked += 1;
    return asked <= count ? start(input) : Promise.reject(new Error(words));
  };
}";
/// Each terminal starts on the branch that it was asked for, and what was asked is kept.
const BRANCHES: &str = "() => {
  const { sessions } = window.electronAPI;
  const start = sessions.spawnTransient;
  window.__branchStarts = [];
  sessions.spawnTransient = async (input) => {
    window.__branchStarts.push(input);
    return { ...(await start(input)), branch: input.branch || 'main' };
  };
}";
/// The first terminal starts, and the second one waits for `__startSecond`.
const SECOND_WAITS: &str = "() => {
  const { sessions } = window.electronAPI;
  const start = sessions.spawnTransient;
  let asked = 0;
  window.__isSecondWaiting = false;
  sessions.spawnTransient = (input) => {
    asked += 1;
    if (asked === 1) return start(input);
    window.__isSecondWaiting = true;
    return new Promise((resolve) => { window.__startSecond = () => resolve(start(input)); });
  };
}";

/// A script for `Setup::after` that calls this function.
pub fn script(function: &str, argument: &Value) -> String {
    format!("({function})({argument});")
}

/// How the core answers when the page asks for a terminal, where it does not just start one. `asked` and `landed` say what came of it.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Answers {
    /// The words of each refusal.
    refusal: String,
    /// Slots that something holds which the page cannot see, such as a start from a phone.
    held_slots: Vec<&'static str>,
    refuses_resumes: bool,
    /// `started` or `refused`: what becomes of the first start once `answer_first_start` lets it go on.
    first: Option<&'static str>,
}

impl Answers {
    /// The page takes this refusal as a reason to try the next slot.
    fn slot_taken() -> Self {
        let words = "That terminal is already running.";
        Self {
            refusal: refusal("CommandTerminalSlotTakenError", words),
            ..Self::default()
        }
    }

    fn holding(slots: &[&'static str]) -> Self {
        Self {
            held_slots: slots.to_vec(),
            ..Self::slot_taken()
        }
    }

    fn first(outcome: &'static str) -> Self {
        Self {
            first: Some(outcome),
            ..Self::slot_taken()
        }
    }

    fn open_elsewhere() -> Self {
        Self {
            refusal: refusal("CommandTerminalStartError", IS_OPEN_ELSEWHERE),
            refuses_resumes: true,
            ..Self::default()
        }
    }

    fn script(&self) -> String {
        let function = include_str!("../seeds/command_terminal_panels.js").trim_end();
        script(function, &json!(self))
    }
}

/// What the page asked for so far, as `ask` makes them.
#[track_caller]
fn asked(app: &App) -> Vec<Value> {
    app.page.read("() => window.__starts.asked", ())
}

fn ask(slot: &str, conversation: Option<&str>) -> Value {
    json!({ "slot": slot, "resumeAgentSessionId": conversation })
}

#[track_caller]
fn asked_slots(app: &App) -> Vec<String> {
    app.page
        .read("() => window.__starts.asked.map((one) => one.slot)", ())
}

/// The slots of the terminals that started.
#[track_caller]
fn landed(app: &App) -> Vec<String> {
    app.page.read("() => window.__starts.landed", ())
}

#[track_caller]
fn answer_first_start(app: &App) {
    app.page.evaluate("() => { window.__answerFirstStart(); }");
}

/// The last start that reached the core, or null.
#[track_caller]
fn last_start(app: &App) -> Value {
    app.page
        .evaluate("() => window.__mockSpawnTransientCalls?.at(-1) ?? null")
}

/// Something of the panel by the end of its name, such as `rail` for `command-terminal-rail`.
pub fn part(app: &App, name: &str) -> Locator {
    app.page.get_by_test_id(&format!("command-terminal-{name}"))
}

/// Clicks the button in the toolbar, which starts nothing by itself.
#[track_caller]
pub fn press_button(app: &App) {
    app.page.get_by_test_id("board-command-terminal").click();
}

/// Opens the panel by its button, and takes New conversation.
#[track_caller]
fn start_one(app: &App) {
    press_button(app);
    part(app, "start-new").click();
}

/// Hides the panel by its keys. One claim.
#[track_caller]
fn hide_layer(app: &App) {
    app.toggle();
    expect(&part(app, "layer")).to_have_count(0);
}

#[track_caller]
fn slots(app: &App, project: &str) -> Vec<String> {
    let entries = app.terminals_of(project).into_iter();
    entries.map(|entry| entry.slot).collect()
}

#[track_caller]
fn first_session(app: &App, project: &str) -> Option<String> {
    let entries = app.terminals_of(project).into_iter();
    entries.map(|entry| entry.session_id).next()
}

/// Two claims.
#[track_caller]
pub fn expect_toast(app: &App, title: &str, text: &str) {
    let toast = app.page.get_by_test_id("toast").having_text(title);
    expect(&toast.get_by_test_id("toast-title")).to_have_text(title);
    expect(&toast.get_by_test_id("toast-body")).to_have_text(text);
}

/// The notice of a refusal has the sentence of the core alone, without the name of the message and of the error in front. Two claims.
#[track_caller]
fn expect_refusal(app: &App, words: &str, title: &str, sentence: &str) {
    let toast = app.page.get_by_test_id("toast").having_text(words);
    expect(&toast.get_by_test_id("toast-body"))
        .timeout(SOON)
        .to_have_text(sentence);
    expect(&toast.get_by_test_id("toast-title")).to_have_text(title);
}

/// Looks from now on after each change of the page whether this is so. It can be over before a test would look.
#[track_caller]
fn watch_for(app: &App, condition: &str) {
    app.page.evaluate(&format!(
        "() => {{
          window.__wasSeen = false;
          new MutationObserver(() => {{ if ({condition}) window.__wasSeen = true; }})
            .observe(document.body, {{ childList: true, subtree: true, characterData: true }});
        }}"
    ));
}

#[track_caller]
fn was_seen(app: &App) -> Value {
    app.page.evaluate("() => window.__wasSeen")
}

// The list of earlier conversations.

/// `Conversation 1` with the id `conversation-1` and so on. The second one has no name and no text, and the third one only its first text.
fn conversations(count: usize) -> Value {
    let conversation = |number: usize| {
        let id = format!("conversation-{number}");
        match number {
            2 => json!({ "agentSessionId": id }),
            3 => json!({ "agentSessionId": id, "firstPrompt": "why does the sidebar count lag?" }),
            _ => json!({ "agentSessionId": id, "label": format!("Conversation {number}") }),
        }
    };
    Value::Array((1..=count).map(conversation).collect())
}

/// A project with these earlier conversations and no terminal.
fn with_history(conversations: &Value) -> Setup {
    Setup {
        after: vec![script(HISTORY, &json!([EARLIER, conversations]))],
        ..Setup::of(EARLIER, "Earlier Project")
    }
}

fn refusing_resumes() -> Setup {
    let mut setup = with_history(&conversations(3));
    setup.after.push(Answers::open_elsewhere().script());
    setup
}

/// Opens the panel with one terminal, and gives its session. Five claims.
///
/// The terminal takes the keyboard as it starts, and again when what was said before is drawn, also from a field in the rail. So this
/// waits for the second time. It has another name when drawing took too long or failed.
#[track_caller]
fn open_one(app: &App) -> String {
    app.open_with(1);
    poll(|| app.terminals_of(EARLIER).len()).to_be(1);
    let session = first_session(app, EARLIER).expect("the terminal that was just there");
    let has_arrived = || {
        let events = read_terminal_trace(&app.page, 0, &["arrival-focus"]);
        events.iter().any(|event| {
            let site = event.detail["site"].as_str().unwrap_or_default();
            event.session_id.as_ref() == Some(&session)
                && ["mount-replay", "replay-watchdog", "replay-error"].contains(&site)
        })
    };
    poll(has_arrived).timeout(10_000).to_be(true);
    session
}

/// The app with three earlier conversations, and one terminal in the panel. Five claims.
#[track_caller]
fn open_with_three() -> App {
    let app = with_history(&conversations(3)).launch();
    open_one(&app);
    app
}

fn rows(app: &App) -> Locator {
    part(app, "earlier-row")
}

fn row(app: &App, conversation: &str) -> Locator {
    app.page.locator(&format!(
        r#"[data-testid="command-terminal-earlier-row"][data-agent-session-id="{conversation}"]"#
    ))
}

/// Whatever the page shows for a conversation.
fn shown_as(app: &App, conversation: &str) -> Locator {
    app.page
        .locator(&format!(r#"[data-agent-session-id="{conversation}"]"#))
}

/// Opens the menu of a conversation and takes something from it. One claim.
#[track_caller]
fn choose(app: &App, conversation: &str, item: &str) {
    row(app, conversation).right_click();
    expect(&part(app, "earlier-menu")).to_be_visible();
    part(app, &format!("earlier-menu-{item}")).click();
}

/// Sets variables of the page, which tell the mock what to answer.
#[track_caller]
fn set(app: &App, values: Value) {
    app.page
        .evaluate_with("(values) => { Object.assign(window, values); }", values);
}

#[track_caller]
fn search_for(app: &App, words: &str) {
    part(app, "earlier-search").fill(words);
}

/// Lets the core answer the search that it holds back.
#[track_caller]
fn answer_search(app: &App) {
    app.page.wait_for_function(
        "() => typeof window.__mockReleaseCommandTerminalHistorySearch === 'function'",
        (),
        15_000,
    );
    app.page
        .evaluate("() => { window.__mockReleaseCommandTerminalHistorySearch(); }");
}

/// The conversations in the list, from top to bottom.
#[track_caller]
fn listed(app: &App) -> Value {
    rows(app).evaluate_all(
        "(rows) => rows
          .sort((one, other) => one.getBoundingClientRect().top - other.getBoundingClientRect().top)
          .map((row) => row.getAttribute('data-agent-session-id'))",
    )
}

pub fn earlier_heading() {
    let app = with_history(&json!([])).launch();
    open_one(&app);
    let rail = part(&app, "rail");
    expect(&rows(&app)).to_have_count(0);
    expect(&part(&app, "earlier-heading")).to_have_count(0);
    expect(&part(&app, "earlier-search")).to_have_count(0);
    expect(&rail).not().to_contain_text("Earlier");
    expect(&rail).not().to_contain_text("resume it from here");
    expect(&rail).to_have_text("Add terminalRunningCommand Terminal 1Hide");
    let widths = || {
        (
            rail.bounding_box().width,
            app.windows().bounding_box().width,
        )
    };
    let (rail_before, terminal_before) = widths();

    // The first conversation ends, and the core says so.
    app.page
        .evaluate_with(HISTORY, json!([EARLIER, conversations(1)]));
    app.page.evaluate_with(
        "(project) => { window.__mockFireCommandTerminalHistoryChanged(project); }",
        EARLIER,
    );
    expect(&part(&app, "earlier-heading")).to_have_text("Earlier");
    expect(&rows(&app)).to_have_count(1);
    // The rail is as wide as before, so the terminal keeps its size.
    let (rail_after, terminal_after) = widths();
    assert!((rail_after - rail_before).abs() <= 1.0);
    assert!((terminal_after - terminal_before).abs() <= 1.0);
}

pub fn earlier_order_and_scroll() {
    let app = with_history(&conversations(300)).launch();
    open_one(&app);
    let rows = rows(&app);
    expect(&rows.first()).to_have_attribute("data-agent-session-id", "conversation-1");
    expect(&rows.first()).to_contain_text("Conversation 1");
    // One without a name shows its first text, and one without that says so. No row is empty.
    expect(&rows.nth(1)).to_contain_text("Untitled conversation");
    expect(&rows.nth(2)).to_contain_text("why does the sidebar count lag?");
    // Only the rows in view are drawn.
    assert!(rows.count() < 60);

    let field = part(&app, "earlier-search");
    let top = field.bounding_box().y;
    part(&app, "earlier").evaluate("(list) => { list.scrollTop = list.scrollHeight; }");
    expect(&row(&app, "conversation-300")).to_be_visible();
    expect(&part(&app, "earlier-heading")).to_be_visible();
    assert_eq!(field.bounding_box().y, top);
    expect(&part(&app, "rail-toggle")).to_be_visible();
}

pub fn earlier_menu() {
    let app = open_with_three();
    row(&app, "conversation-1").right_click();
    let menu = part(&app, "earlier-menu");
    expect(&menu).to_be_visible();
    expect(&menu.get_by_role(&Role::of("button"))).to_have_texts(&["Resume", "Rename", "Remove"]);

    part(&app, "earlier-menu-resume").click();
    expect(&menu).to_have_count(0);
    poll(|| last_start(&app)["resumeAgentSessionId"].clone()).to_be("conversation-1");
}

pub fn earlier_rename() {
    let app = open_with_three();
    choose(&app, "conversation-1", "rename");
    let field = part(&app, "earlier-name-field");
    expect(&field).to_be_focused();
    expect(&field).to_have_value("Conversation 1");
    field.fill("Rail fix");
    field.press("Enter");

    expect(&row(&app, "conversation-1")).to_contain_text("Rail fix");
    assert_eq!(
        app.page.evaluate(RENAMES),
        json!([{ "projectId": EARLIER, "agentSessionId": "conversation-1", "name": "Rail fix" }])
    );
}

pub fn earlier_rename_given_up() {
    let app = open_with_three();
    choose(&app, "conversation-1", "rename");
    let field = part(&app, "earlier-name-field");
    field.fill("Discarded");
    field.press("Escape");
    let row = row(&app, "conversation-1");
    expect(&row).to_contain_text("Conversation 1");
    // Escape was for the field, and not for the panel.
    expect(&app.panel()).to_be_visible();

    choose(&app, "conversation-1", "rename");
    field.press("Enter");
    expect(&row).to_be_visible();
    assert_eq!(app.page.evaluate(RENAMES), Value::Null);
}

pub fn earlier_remove() {
    let app = open_with_three();
    choose(&app, "conversation-1", "remove");
    part(&app, "earlier-remove-cancel").click();
    expect(&row(&app, "conversation-1")).to_be_visible();

    choose(&app, "conversation-1", "remove");
    part(&app, "earlier-remove-confirm").click();
    expect(&row(&app, "conversation-1")).to_have_count(0);
    expect(&rows(&app)).to_have_count(2);
    // The question lay over the panel, which is still there with its terminal.
    app.expect_windows(1);
}

pub fn search_adds_text_matches() {
    let app = with_history(&json!([
        { "agentSessionId": "by-name", "label": "Did the release happen" },
        {
            "agentSessionId": "by-prompt",
            "label": "Translated files",
            "firstPrompt": "link the release tag",
        },
        { "agentSessionId": "by-text", "label": "Fix the save hotkey" },
        { "agentSessionId": "no-match", "label": "Unrelated" },
    ]))
    .launch();
    open_one(&app);
    expect(&rows(&app)).to_have_count(4);
    let texts = json!({
        "by-text": "goes out in the next release, so keep it",
        "by-name": "also the release",
    });
    set(
        &app,
        json!({
            "__mockHoldCommandTerminalHistorySearch": true,
            "__mockCommandTerminalHistoryText": texts,
        }),
    );

    // The names and the first texts are searched here, and a line says that the core still looks for more.
    search_for(&app, "release");
    poll(|| listed(&app)).to_be(json!(["by-name", "by-prompt"]));
    expect(&part(&app, "earlier-searching")).to_be_visible();
    expect(&part(&app, "earlier-empty")).to_have_count(0);
    expect(&part(&app, "earlier-snippet")).to_have_texts(&["link the release tag"]);
    let top = rows(&app).first().bounding_box().y;

    answer_search(&app);
    expect(&part(&app, "earlier-text-heading")).to_have_text("In conversations");
    // One that its name has found is not there a second time.
    poll(|| listed(&app)).to_be(json!(["by-name", "by-prompt", "by-text"]));
    assert_eq!(rows(&app).first().bounding_box().y, top);
    expect(&part(&app, "earlier-searching")).to_have_count(0);
    expect(&shown_as(&app, "by-text").locator("mark")).to_have_text("release");

    part(&app, "earlier-search-clear").click();
    expect(&rows(&app)).to_have_count(4);
}

pub fn search_for_something_else() {
    let conversation = json!([{ "agentSessionId": "by-text", "label": "Fix the save hotkey" }]);
    let app = with_history(&conversation).launch();
    open_one(&app);
    let texts = json!({ "by-text": "goes out in the next release" });
    set(&app, json!({ "__mockCommandTerminalHistoryText": texts }));
    let found = shown_as(&app, "by-text");
    search_for(&app, "rele");
    expect(&found.locator("mark")).to_have_text("rele");

    // More letters of the same word: the row stays while the core is asked again.
    set(
        &app,
        json!({ "__mockHoldCommandTerminalHistorySearch": true }),
    );
    search_for(&app, "release");
    expect(&found).to_be_visible();
    answer_search(&app);
    expect(&found.locator("mark")).to_have_text("release");

    // Another word: the row goes at once.
    search_for(&app, "hotkeyz");
    expect(&found).to_have_count(0);
    expect(&part(&app, "earlier-searching")).to_be_visible();
}

pub fn search_without_a_match() {
    let app = open_with_three();
    set(
        &app,
        json!({ "__mockHoldCommandTerminalHistorySearch": true }),
    );
    search_for(&app, "zzz");
    let nothing = part(&app, "earlier-empty");
    expect(&part(&app, "earlier-searching")).to_be_visible();
    expect(&nothing).to_have_count(0);
    expect(&part(&app, "earlier-heading")).to_have_count(0);

    answer_search(&app);
    expect(&nothing).to_contain_text("No conversations match");
    expect(&nothing).to_contain_text("\"zzz\"");

    let field = part(&app, "earlier-search");
    field.press("Escape");
    expect(&field).to_have_value("");
    expect(&rows(&app)).to_have_count(3);
    expect(&app.panel()).to_be_visible();
}

/// The text of the conversations cannot be searched, and the list says so. One claim.
#[track_caller]
fn expect_no_index(app: &App) {
    expect(&part(app, "earlier-indexing-off"))
        .to_have_text("Indexing is off, so conversation text was not searched");
}

pub fn search_without_an_index() {
    let app = open_with_three();
    set(
        &app,
        json!({ "__mockCommandTerminalHistoryIndexingOff": true }),
    );
    search_for(&app, "Conversation 1");
    expect_no_index(&app);
    expect(&rows(&app)).to_have_count(1);
}

pub fn search_without_an_index_or_a_match() {
    let app = open_with_three();
    set(
        &app,
        json!({ "__mockCommandTerminalHistoryIndexingOff": true }),
    );
    search_for(&app, "zzz");
    expect(&part(&app, "earlier-empty")).to_contain_text("No conversations match");
    expect_no_index(&app);
    expect(&rows(&app)).to_have_count(0);
}

/// Clicks the first conversation, which has no hint while it can be clicked, and watches for its cover to say that it resumes. One claim.
#[track_caller]
fn resume_first(app: &App) {
    let first = rows(app).first();
    first.hover();
    expect(&first).to_have_accessible_description("");
    watch_for(
        app,
        "document.body.textContent?.includes('Resuming conversation...')",
    );
    first.click();
}

pub fn resumes_in_an_unused_terminal() {
    let app = with_history(&conversations(3)).launch();
    let unused = open_one(&app);
    resume_first(&app);
    poll(|| was_seen(&app)).to_be(true);
    poll(|| last_start(&app)["resumeAgentSessionId"].clone()).to_be("conversation-1");
    assert_eq!(last_start(&app)["slot"], "slot-1");
    // The same window has the conversation now, and the unused terminal is gone.
    app.expect_windows(1);
    let unused = Some(unused);
    poll(|| first_session(&app, EARLIER)).until(|session| *session != unused);
    // One that runs is no earlier one.
    expect(&shown_as(&app, "conversation-1"))
        .timeout(SOON)
        .to_have_count(0);
}

pub fn resumes_beside_a_used_terminal() {
    let app = with_history(&conversations(3)).launch();
    let used = open_one(&app);
    // The core says once that somebody has typed into it.
    app.page.evaluate_with(
        "async (id) => {
          const session = (await window.electronAPI.sessions.list()).find((one) => one.id === id);
          if (session) window.__mockFireStatus(id, { ...session, hasUserInput: true });
        }",
        &used,
    );
    resume_first(&app);
    app.expect_windows(2);
    poll(|| was_seen(&app)).to_be(true);
    assert_matches(
        &last_start(&app),
        &json!({ "slot": "slot-2", "resumeAgentSessionId": "conversation-1" }),
    );
    assert_matches(&app.sessions_by_slot(EARLIER), &json!({ "slot-1": used }));
}

/// First the conversation, and then a new one in the same slot.
fn resume_and_new_one() -> [Value; 2] {
    [ask("slot-1", Some("conversation-1")), ask("slot-1", None)]
}

pub fn refused_resume() {
    // Three starts and a notice take a while on a busy computer.
    set_timeout(45_000);
    // The core refuses only after the unused terminal has ended, so the window would have nothing in it. It gets a new terminal.
    let app = refusing_resumes().launch();
    let unused = open_one(&app);
    let before = asked(&app).len();
    assert_eq!(before, 1);
    rows(&app).first().click();

    expect_toast(&app, "Couldn't resume conversation", IS_OPEN_ELSEWHERE);
    poll(|| asked(&app).split_off(before)).to_be(resume_and_new_one());
    settle_frames(&app.page, LATE);
    assert_eq!(asked(&app).len(), before + 2);

    app.expect_windows(1);
    let is_new_one_running = || {
        let sessions = app.sessions_by_slot(EARLIER);
        let session = sessions["slot-1"].as_str();
        session.is_some_and(|session| session != unused && app.running_among(&[session]).len() == 1)
    };
    poll(is_new_one_running).to_be(true);
}

pub fn refused_resume_and_start() {
    let app = refusing_resumes().launch();
    open_one(&app);
    let before = asked(&app).len();
    // Now the new terminal in its place is refused too.
    let words = refusal(
        "CommandTerminalStartError",
        "The terminal shell did not start.",
    );
    set(&app, json!({ "__refusesStarts": words }));
    rows(&app).first().click();

    let toast = app.page.get_by_test_id("toast");
    let toast = toast.having_text("Couldn't resume conversation");
    expect(&toast.get_by_test_id("toast-body")).to_have_text(IS_OPEN_ELSEWHERE);
    app.expect_windows(0);
    settle_frames(&app.page, LATE);
    assert_eq!(asked(&app).split_off(before), resume_and_new_one());
}

pub fn earlier_with_four_terminals() {
    // Four terminals take a while on a busy computer.
    set_timeout(45_000);
    let app = open_with_three();
    for count in 2..=4 {
        app.add_terminal(count);
    }
    let first = rows(&app).first();
    expect(&first).timeout(SOON).to_be_disabled();
    expect(&first).to_have_accessible_description("Stop one of the four to add another");

    let before = app.starts_in(EARLIER);
    let anyway = Click {
        force: true,
        ..Click::default()
    };
    first.click_with(anyway);
    assert_eq!(app.starts_in(EARLIER), before);

    // Resume is off in the menu too. A new name starts nothing, so Rename is not.
    first.click_with(Click {
        button: Button::Right,
        ..anyway
    });
    expect(&part(&app, "earlier-menu-resume")).to_be_disabled();
    part(&app, "earlier-menu-rename").click();
    let field = part(&app, "earlier-name-field");
    field.fill("Named at the cap");
    field.press("Enter");
    expect(&row(&app, "conversation-1")).to_contain_text("Named at the cap");
}

// The panel without a terminal. It has one large button to start with, and starts nothing by itself.

fn empty() -> Setup {
    Setup::restored(Vec::new())
}

fn empty_with(answers: &Answers) -> Setup {
    Setup {
        after: vec![answers.script()],
        ..empty()
    }
}

/// The same with one earlier conversation.
fn empty_with_history(answers: Option<&Answers>) -> Setup {
    let mut setup = empty();
    let history = json!([RESTORE, conversations(1)]);
    setup.after.push(script(HISTORY, &history));
    setup.after.extend(answers.map(Answers::script));
    setup
}

/// One window, no offer any more, and one start that reached the core. Three claims.
#[track_caller]
fn expect_one_start(app: &App) {
    app.expect_windows(1);
    expect(&part(app, "start-new")).to_have_count(0);
    settle_frames(&app.page, LATE);
    assert_eq!(app.starts_in(RESTORE), 1);
}

pub fn open_offers_a_start() {
    let app = empty().launch();
    press_button(&app);
    let start = part(&app, "start-new");
    expect(&start).to_be_visible();
    settle_frames(&app.page, LATE);
    assert_eq!(app.starts_in(RESTORE), 0);
    app.expect_windows(0);
    // There is one way to start. The rail has no second one.
    let add = part(&app, "new");
    expect(&add).to_have_count(0);

    start.click();
    expect_one_start(&app);
    expect(&add).to_be_visible();
}

pub fn enter_starts_one() {
    let app = empty().launch();
    app.toggle();
    expect(&part(&app, "start-new")).to_be_focused();
    app.page.press("Enter");
    expect_one_start(&app);
}

pub fn held_enter_starts_nothing() {
    let app = empty().launch();
    app.page.get_by_test_id("board-command-terminal").focus();
    app.page.key_down("Enter");
    let start = part(&app, "start-new");
    expect(&start).to_be_focused();
    // A key that goes down again without coming up is one that is held.
    app.page.key_down("Enter");
    app.page.key_down("Enter");
    app.page.key_up("Enter");
    settle_frames(&app.page, LATE);
    assert_eq!(app.starts_in(RESTORE), 0);
    expect(&start).to_be_visible();
}

pub fn earlier_row_in_an_empty_panel() {
    let app = empty_with_history(None).launch();
    press_button(&app);
    expect(&part(&app, "start-new")).to_be_visible();
    rows(&app).click();
    expect_one_start(&app);
    let resumed = app.page.evaluate(
        "() => window.__mockSpawnTransientCalls.map((call) => call.resumeAgentSessionId)",
    );
    assert_eq!(resumed, json!(["conversation-1"]));
}

pub fn no_offer_with_running_terminals() {
    let app = Setup::restored(vec![
        restored_terminal("live-1", "slot-1"),
        restored_terminal("live-2", "slot-2"),
    ])
    .launch();
    watch_for(
        &app,
        r#"document.querySelector('[data-testid="command-terminal-start-new"]')"#,
    );
    press_button(&app);
    app.expect_windows(2);
    poll(|| app.sessions_by_slot(RESTORE)).to_be(json!({ "slot-1": "live-1", "slot-2": "live-2" }));
    assert_eq!(was_seen(&app), false);
    assert_eq!(app.starts_in(RESTORE), 0);
}

pub fn terminal_comes_to_an_empty_panel() {
    let app = empty().launch();
    press_button(&app);
    let start = part(&app, "start-new");
    expect(&start).to_be_visible();
    app.run_unseen(RESTORE, "from-phone", "slot-1");

    app.expect_windows(1);
    expect(&start).to_have_count(0);
    poll(|| app.sessions_by_slot(RESTORE)).to_be(json!({ "slot-1": "from-phone" }));
    assert_eq!(app.starts_in(RESTORE), 0);
}

pub fn start_with_a_held_slot() {
    let app = empty_with(&Answers::holding(&["slot-1"])).launch();
    start_one(&app);
    poll(|| slots(&app, RESTORE)).to_be(["slot-2"]);
    expect_one_start(&app);
    assert_eq!(asked_slots(&app), ["slot-1", "slot-2"]);
    assert_eq!(toast_count_right_now(&app.page, ""), 0);
}

pub fn earlier_row_with_held_slots() {
    let answers = Answers::holding(&["slot-1", "slot-2"]);
    let app = empty_with_history(Some(&answers)).launch();
    press_button(&app);
    rows(&app).click();
    poll(|| slots(&app, RESTORE)).to_be(["slot-3"]);
    expect_one_start(&app);
    let wanted = ["slot-1", "slot-2", "slot-3"].map(|slot| ask(slot, Some("conversation-1")));
    assert_eq!(asked(&app), wanted);
    assert_eq!(toast_count_right_now(&app.page, ""), 0);
}

pub fn start_with_all_slots_held() {
    let all = ["slot-1", "slot-2", "slot-3", "slot-4"];
    let app = empty_with(&Answers::holding(&all)).launch();
    start_one(&app);
    let title = app
        .page
        .get_by_test_id("toast")
        .get_by_test_id("toast-title");
    expect(&title).to_have_text("Couldn't start Command Terminal");
    app.expect_windows(0);
    assert_eq!(asked_slots(&app), all);
}

/// The slot of the window that has the keyboard.
#[track_caller]
fn slot_in_use(app: &App) -> Value {
    app.page.evaluate(
        "() => {
          const { focusedWindowId, windows } = window.__zustandStores.commandWindow.getState();
          return windows[focusedWindowId]?.anchor ?? null;
        }",
    )
}

pub fn start_lands_after_a_reopen() {
    let app = empty_with(&Answers::first("started")).launch();
    start_one(&app);
    poll(|| asked(&app).len()).to_be(1);

    // Hidden while that terminal starts, the panel comes back empty and offers to start one.
    hide_layer(&app);
    app.toggle();
    let start = part(&app, "start-new");
    expect(&start).to_be_visible();
    // The first terminal has slot-1 already, so this one goes on to slot-2.
    start.click();
    poll(|| app.window_slots()).to_be(["slot-2"]);
    poll(|| landed(&app)).to_be(["slot-2"]);

    answer_first_start(&app);
    poll(|| app.window_slots()).to_be(["slot-1", "slot-2"]);
    app.expect_windows(2);
    expect(&app.page.get_by_test_id("board-command-terminal")).to_have_attribute("data-count", "2");
    // The late one does not take the keyboard from the one in use.
    settle_frames(&app.page, LATE);
    assert_eq!(slot_in_use(&app), "slot-2");
    let mut landed = landed(&app);
    landed.sort();
    assert_eq!(landed, ["slot-1", "slot-2"]);
    assert_eq!(asked_slots(&app), ["slot-1", "slot-1", "slot-2"]);
}

pub fn phone_terminal_waits() {
    let app = empty().launch();
    start_one(&app);
    expect_one_start(&app);

    // Only the row of the session comes, as from a phone. The page is not told to look which slot it has.
    app.page.evaluate_with(
        "(projectId) => {
          const row = {
            id: 'from-phone', taskId: 'from-phone', projectId, pid: 4242, status: 'running', shell: 'bash',
            cwd: '/mock/project', startedAt: new Date().toISOString(), exitCode: null, resuming: false,
            transient: true, commandTerminalSlot: 'slot-2', commandTerminalBranch: 'main',
          };
          window.__mockPreConfigure((state) => { state.sessions.push(row); });
          window.__zustandStores.session.getState().upsertSession(row);
        }",
        RESTORE,
    );
    expect(&app.page.get_by_test_id("board-command-terminal")).to_have_attribute("data-count", "2");
    settle_frames(&app.page, LATE);
    app.expect_windows(1);
    assert_eq!(slots(&app, RESTORE), ["slot-1"]);

    hide_layer(&app);
    app.toggle();
    app.expect_windows(2);
    poll(|| app.sessions_by_slot(RESTORE)["slot-2"].clone()).to_be("from-phone");
}

pub fn refused_start_keeps_the_row() {
    let app = empty_with_history(Some(&Answers::first("refused"))).launch();
    start_one(&app);
    poll(|| asked(&app).len()).to_be(1);

    // Nobody has used the terminal that is starting, so the conversation takes its place and waits for its slot.
    rows(&app).click();
    let waiting = || {
        app.page.evaluate_with(
            "(slot) => {
              const { pendingCommandTerminalResumes } = window.__zustandStores.session.getState();
              return pendingCommandTerminalResumes[slot]?.agentSessionId ?? null;
            }",
            format!("{RESTORE}::slot-1"),
        )
    };
    poll(waiting).to_be("conversation-1");

    answer_first_start(&app);
    poll(|| slots(&app, RESTORE)).to_be(["slot-2"]);
    assert_eq!(
        asked(&app),
        [ask("slot-1", None), ask("slot-2", Some("conversation-1"))]
    );
    assert_eq!(toast_count_right_now(&app.page, ""), 0);
}

pub fn refusal_after_a_hide() {
    let app = empty_with(&Answers::first("refused")).launch();
    start_one(&app);
    poll(|| asked(&app).len()).to_be(1);
    hide_layer(&app);

    answer_first_start(&app);
    let toast = app.page.get_by_test_id("toast");
    expect(&toast).to_have_count(1);
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Couldn't start Command Terminal");
    settle_frames(&app.page, LATE);
    assert_eq!(asked_slots(&app), ["slot-1"]);
    assert_eq!(app.window_slots(), [""; 0]);
    expect(&toast).to_have_count(1);
}

pub fn start_lands_after_a_project_switch() {
    let mut running = restored_terminal("other-running", "slot-2");
    running["projectId"] = json!(OTHER);
    let mut setup = empty_with(&Answers::first("started"));
    setup.projects.push((OTHER, "Other Project"));
    setup.terminals.push(running);
    let app = setup.launch();
    start_one(&app);
    poll(|| asked_slots(&app)).to_be(["slot-1"]);

    // The switch hides the panel, and the user opens the one of the other project.
    app.switch_behind_panel(OTHER);
    poll(|| app.open_project()).to_be(Some(OTHER.to_owned()));
    expect(&part(&app, "layer")).to_have_count(0);
    app.toggle();
    poll(|| app.window_slots()).to_be(["slot-2"]);

    // The first project's terminal starts now. It is kept for its project, and the panel of the other one gets no window for it.
    answer_first_start(&app);
    poll(|| app.sessions_by_slot(RESTORE)["slot-1"].clone()).until(Value::is_string);
    settle_frames(&app.page, LATE);
    assert_eq!(app.window_slots(), ["slot-2"]);
    app.expect_windows(1);
    assert_eq!(landed(&app), ["slot-1"]);
    assert_eq!(asked_slots(&app), ["slot-1"]);
}

// A terminal and what is around it.

/// Opens the panel and sees its one window. Three claims.
#[track_caller]
fn open_and_see(app: &App) {
    app.open();
    expect(&app.windows()).to_be_visible();
}

/// The same, and the agent is on screen. Three claims.
#[track_caller]
fn open_ready(app: &App) {
    open_and_see(app);
    mark_first_output(&app.page, FIRST);
}

/// The element of the terminal that has the keyboard. It is there once the terminal is drawn.
fn keyboard(app: &App) -> Locator {
    app.windows().locator(".xterm-helper-textarea").first()
}

/// The same, and the terminal is drawn. Four claims.
#[track_caller]
fn open_drawn(app: &App) {
    open_ready(app);
    expect(&keyboard(app)).timeout(LONG).to_be_attached();
}

/// The bar below the terminal.
fn bar(app: &App) -> Locator {
    app.windows().get_by_test_id("usage-bar")
}

pub fn changes_of_one_window() {
    // Two windows and two menus take a while on a busy computer.
    set_timeout(45_000);
    let app = Setup::numbered().launch();
    app.open_terminals(2);
    let ids = app.window_ids();
    let slots: Vec<&String> = ids.keys().collect();
    assert_eq!(slots, ["slot-1", "slot-2"]);
    let menu_of = |slot: &str| {
        let frame = format!("window-frame-{}", ids[slot]);
        let actions = Role::exactly("button", "Actions");
        app.page.get_by_test_id(&frame).get_by_role(&actions)
    };
    let show = app.page.get_by_text_exactly("Show changes");
    menu_of("slot-1").click();
    show.click();
    poll(|| app.shown_changes())
        .timeout(SOON)
        .to_be([format!("command-terminal::{MULTI}::slot-1")]);

    // The menu of the other window still offers to show them, and that of the first one to hide them.
    menu_of("slot-2").click();
    expect(&show).to_be_visible();
    menu_of("slot-2").click();
    menu_of("slot-1").click();
    expect(&app.page.get_by_text_exactly("Hide changes")).to_be_visible();
}

/// The agent says which model it has, and what it has used.
#[track_caller]
fn say_usage(app: &App, model: Value) {
    app.page.evaluate_with(
        "([id, model]) => {
          window.__zustandStores.session.getState().updateUsage(id, {
            model,
            contextWindow: {
              usedPercentage: 10, usedTokens: 500, cacheTokens: 0, totalInputTokens: 400, totalOutputTokens: 100,
              contextWindowSize: 200000,
            },
            cost: { totalCostUsd: 0.002, totalDurationMs: 1200 },
          });
        }",
        json!([FIRST, model]),
    );
}

pub fn no_context_bar_while_starting() {
    let app = Setup {
        after: vec![NEVER_STARTS.to_owned()],
        ..Setup::numbered()
    }
    .launch();
    open_and_see(&app);
    // Nothing comes after this any more, so what is drawn now is all.
    settle_frames(&app.page, 2);
    expect(&bar(&app)).not().to_be_visible();
}

pub fn context_bar_of_a_terminal() {
    let app = Setup::numbered().launch();
    open_and_see(&app);
    let bar = bar(&app);
    expect(&bar).to_be_visible();
    say_usage(
        &app,
        json!({ "id": "claude-opus", "displayName": "Claude Opus" }),
    );
    expect(&bar).timeout(SOON).to_contain_text("Claude Opus");
    expect(&bar).not().to_contain_text("Starting agent...");

    // No task has this session, so the name of the agent comes from the project.
    expect(&bar).timeout(SOON).to_contain_text("Claude Code");
    expect(&bar).not().to_contain_text("Starting agent...");
}

pub fn context_bar_picker() {
    let app = Setup::numbered().launch();
    open_and_see(&app);
    let bar = bar(&app);
    expect(&bar).to_be_visible();
    say_usage(
        &app,
        json!({
            "id": "claude-opus-4-8",
            "displayName": "Opus 4.8 (1M context)",
            "effort": "xhigh",
        }),
    );
    let model = app.windows().get_by_test_id("context-bar-model-trigger");
    expect(&model).to_be_visible();
    expect(&app.windows().get_by_test_id("context-bar-effort-trigger")).to_be_visible();

    // The list lies over the page and not in the window.
    model.click();
    app.page
        .get_by_test_id("context-bar-model-popover-option-sonnet")
        .click();
    let calls: Vec<Value> = app.page.read(
        "() => window.electronAPI.sessions.__injectSettingsCalls",
        (),
    );
    assert_eq!(calls.len(), 1);
    assert_matches(
        &calls[0],
        &json!({ "sessionId": FIRST, "agent": "claude", "model": "sonnet" }),
    );
    // There is no task that could keep it.
    let kept = app
        .page
        .evaluate("() => window.__mockSetRuntimeOverrideCalls ?? []");
    assert_eq!(kept, json!([]));
}

pub fn maximize_keeps_the_focus() {
    let app = Setup::numbered().launch();
    open_drawn(&app);
    let keyboard = keyboard(&app);
    keyboard.focus();
    expect(&keyboard).to_be_focused();

    // With the keyboard on the button, the next key would go there and not to the agent.
    part(&app, "panel-maximize").click();
    expect(&app.panel()).to_have_attribute("data-maximized", "true");
    expect(&keyboard).timeout(SOON).to_be_focused();

    app.page.press("Control+Shift+M");
    expect(&app.panel()).to_have_attribute("data-maximized", "false");
    expect(&keyboard).timeout(SOON).to_be_focused();
}

// Stop shows what the agent does: a ring that turns while it works, one that stands still while it waits, and none before it has started.

fn stop_button(app: &App) -> Locator {
    app.page.get_by_test_id("command-bar-terminate-button")
}

/// `working` or `idle`.
fn ring(app: &App, state: &str) -> Locator {
    stop_button(app).locator(&format!(r#"[data-mark="control-stop-{state}"]"#))
}

fn any_ring(app: &App) -> Locator {
    stop_button(app).locator(r#"[data-mark^="control-stop-"]"#)
}

fn plain_icon(app: &App) -> Locator {
    stop_button(app).locator(".lucide-circle-stop")
}

#[track_caller]
fn set_activity(app: &App, activity: &str) {
    app.page.evaluate_with(
        "([id, activity]) => { window.__zustandStores.session.getState().updateActivity(id, activity); }",
        [FIRST, activity],
    );
}

/// The agent does this now, and Stop has the ring for it. One claim.
#[track_caller]
fn wait_for_ring(app: &App, activity: &str, state: &str) {
    set_activity(app, activity);
    expect(&ring(app, state)).timeout(SOON).to_be_visible();
}

/// Presses in the middle of Stop, which is inside its square, and does not let go.
#[track_caller]
fn press_stop(app: &App) {
    let (x, y) = stop_button(app).bounding_box().middle();
    app.page.mouse_move(x, y);
    app.page.mouse_down();
}

pub fn ring_while_thinking() {
    let app = Setup::numbered().launch();
    open_and_see(&app);
    expect(&plain_icon(&app)).timeout(SOON).to_be_visible();
    settle_frames(&app.page, 2);
    expect(&any_ring(&app)).to_have_count(0);

    mark_first_output(&app.page, FIRST);
    wait_for_ring(&app, "thinking", "working");
    expect(&ring(&app, "working")).to_have_class(pattern("text-active", ""));
    expect(&ring(&app, "idle")).to_have_count(0);
    expect(&plain_icon(&app)).to_have_count(0);
}

pub fn ring_while_idle() {
    let app = Setup::numbered().launch();
    open_ready(&app);
    wait_for_ring(&app, "idle", "idle");
    expect(&ring(&app, "idle")).to_have_class(pattern("text-attention", ""));
    // The one that turns is another drawing.
    expect(&ring(&app, "working")).to_have_count(0);
    expect(&plain_icon(&app)).to_have_count(0);
}

pub fn stop_while_its_icon_changes() {
    let app = Setup::numbered().launch();
    open_ready(&app);
    expect(&plain_icon(&app)).timeout(SOON).to_be_visible();

    // The icon that the press began on is taken out of the page and another one comes. A browser gives no click for such a press, unless
    // something around both stays.
    press_stop(&app);
    wait_for_ring(&app, "thinking", "working");
    app.page.mouse_up();
    app.expect_windows(0);
}

pub fn stop_while_its_mark_changes() {
    let app = Setup::numbered().launch();
    open_ready(&app);
    wait_for_ring(&app, "thinking", "working");

    // The same with two rings, where only what is inside the icon changes.
    press_stop(&app);
    wait_for_ring(&app, "idle", "idle");
    app.page.mouse_up();
    app.expect_windows(0);
}

pub fn stop_takes_a_while() {
    let app = Setup {
        after: vec![
            "window.electronAPI.sessions.killTransient = () => new Promise((resolve) => { window.__endStop = resolve; });"
                .to_owned(),
        ],
        ..Setup::numbered()
    }
    .launch();
    open_ready(&app);
    // With a ring there first, that it goes says something.
    wait_for_ring(&app, "thinking", "working");
    let stop = stop_button(&app);
    stop.click();
    expect(&stop).timeout(SOON).to_be_disabled();
    expect(&stop.locator(".lucide-loader-circle")).to_be_visible();
    expect(&any_ring(&app)).to_have_count(0);
    app.expect_windows(1);

    app.page.evaluate("() => { window.__endStop?.(); }");
    app.expect_windows(0);
    // A notice would have come before the window went.
    assert_eq!(
        toast_count_right_now(&app.page, "Couldn't stop the terminal"),
        0
    );
}

pub fn stop_fails() {
    let app = Setup {
        after: vec![
            "window.electronAPI.sessions.killTransient = () => Promise.reject(new Error('kill failed'));"
                .to_owned(),
        ],
        ..Setup::numbered()
    }
    .launch();
    open_ready(&app);
    stop_button(&app).click();
    let title = "Couldn't stop the terminal";
    expect(&app.page.get_by_test_id("toast").having_text(title)).to_be_visible();
    expect_toast(&app, title, "Its process may still be running.");
    // The user wanted it gone, so the window goes all the same.
    app.expect_windows(0);
}

// The page tells the core which terminals can be seen. The core sends the output of no other one.

/// Each list of sessions that the page has told the core.
#[track_caller]
fn told_as_seen(app: &App) -> Vec<Vec<String>> {
    app.page
        .read("() => window.electronAPI.sessions.__setFocusedCalls", ())
}

/// The core was told that this one can be seen. One claim.
#[track_caller]
fn expect_seen(app: &App, session: &str) {
    poll(|| {
        let told = told_as_seen(app);
        told.iter().flatten().any(|one| one == session)
    })
    .to_be(true);
}

#[track_caller]
fn forget_what_was_told(app: &App) {
    app.page
        .evaluate("() => { window.electronAPI.sessions.__setFocusedCalls.length = 0; }");
}

#[track_caller]
fn show_backlog(app: &App) {
    app.page.get_by_test_id("view-toggle-backlog").click();
    app.page.get_by_test_id("backlog-view").wait_visible(5_000);
}

pub fn focused_from_the_backlog() {
    let app = Setup::with_agent().launch();
    forget_what_was_told(&app);
    // The board and its panel at the bottom are gone there, and the Command Terminal still gets its output.
    show_backlog(&app);
    open_and_see(&app);
    expect_seen(&app, IN_BACKGROUND);
}

pub fn not_focused_behind_the_backlog() {
    set_timeout(30_000);
    let app = Setup::with_agent().launch();
    expect_seen(&app, TASK_SESSION);

    forget_what_was_told(&app);
    show_backlog(&app);
    poll(|| !told_as_seen(&app).is_empty()).to_be(true);
    let last = told_as_seen(&app).pop().unwrap_or_default();
    assert!(!last.iter().any(|one| one == TASK_SESSION));

    // It is back with the board.
    forget_what_was_told(&app);
    app.page.get_by_test_id("view-toggle-board").click();
    app.page
        .locator(r#"[data-swimlane-name="To Do"]"#)
        .wait_visible(5_000);
    expect_seen(&app, TASK_SESSION);
}

// A terminal that gets less room has to become smaller, or its last lines are cut off. That is where an agent has its input.

#[derive(Clone, Copy, Debug, Deserialize)]
struct Grid {
    cols: i64,
    rows: i64,
}

/// The size that the page last gave to a terminal.
#[track_caller]
fn last_grid(app: &App, session: &str) -> Option<Grid> {
    app.page.read(
        "(id) => window.electronAPI.sessions.__resizeCalls.filter((call) => call.sessionId === id).at(-1) ?? null",
        session,
    )
}

/// A terminal that is drawn, and its size. From here on the page counts how often the windows get another size. Five claims.
#[track_caller]
fn open_settled() -> (App, Grid) {
    let app = Setup {
        after: vec![
            "window.addEventListener('terminal-panel-resize', () => { window.__windowSizes += 1; });"
                .to_owned(),
        ],
        ..Setup::numbered()
    }
    .launch();
    open_drawn(&app);
    poll(|| last_grid(&app, FIRST))
        .timeout(LONG)
        .until(Option::is_some);
    let grid = last_grid(&app, FIRST).expect("the size that was just there");
    app.page.evaluate(
        "() => {
          window.electronAPI.sessions.__resizeCalls.length = 0;
          window.__windowSizes = 0;
        }",
    );
    (app, grid)
}

/// The windows kept their size, so the terminal has seen by itself that it has less room. One claim.
#[track_caller]
fn expect_windows_unchanged(app: &App) {
    assert_eq!(app.page.evaluate("() => window.__windowSizes"), 0);
}

pub fn refit_when_the_footer_grows() {
    let (app, before) = open_settled();
    // As when it needs a second line.
    bar(&app).evaluate("(bar) => { bar.style.minHeight = '160px'; }");
    poll(|| last_grid(&app, FIRST))
        .timeout(LONG)
        .until(|grid| grid.is_some_and(|grid| grid.rows < before.rows));
    expect_windows_unchanged(&app);
}

pub fn refit_when_changes_open() {
    let (app, before) = open_settled();
    app.windows()
        .get_by_role(&Role::exactly("button", "Actions"))
        .click();
    app.page.get_by_text_exactly("Show changes").click();
    poll(|| last_grid(&app, FIRST))
        .timeout(LONG)
        .until(|grid| grid.is_some_and(|grid| grid.cols < before.cols));
    expect_windows_unchanged(&app);
}

// Another branch ends the terminal and starts a new one in the same window.

fn with_branches() -> Setup {
    Setup {
        after: vec![script(BRANCHES, &Value::Null)],
        ..Setup::numbered()
    }
}

/// Opens the list of branches, and gives the one named develop.
#[track_caller]
fn find_develop(app: &App) -> Locator {
    app.page.get_by_test_id("branch-picker-chip").click();
    let develop = app.page.locator(r#"button:has-text("develop")"#);
    develop.wait_visible(15_000);
    develop
}

/// The page has the new terminal now. One claim.
#[track_caller]
fn expect_second_session(app: &App) {
    poll(|| first_session(app, MULTI))
        .timeout(LONG)
        .to_be(Some(SECOND.to_owned()));
}

pub fn typing_after_a_branch_switch() {
    set_timeout(45_000);
    let app = with_branches().launch();
    open_ready(&app);
    let pane = app.page.get_by_test_id("command-bar-terminal-pane");
    expect(&pane).timeout(LONG).to_be_attached();
    expect(&pane).to_have_attribute("data-session-id", FIRST);
    expect(&keyboard(&app)).timeout(LONG).to_be_attached();

    let develop = find_develop(&app);
    poll(|| last_grid(&app, FIRST).is_some())
        .timeout(LONG)
        .to_be(true);
    let before = last_grid(&app, FIRST);
    develop.click();

    // The new terminal starts with the size that the old one had.
    let starts = || -> Vec<Value> { app.page.read("() => window.__branchStarts", ()) };
    poll(|| starts().len()).timeout(LONG).to_be(2);
    let start = starts().remove(1);
    assert_eq!(start["branch"], "develop");
    let before = present(before, "size of the first terminal");
    assert_eq!(start["cols"], before.cols);
    assert_eq!(start["rows"], before.rows);

    expect_second_session(&app);
    mark_first_output(&app.page, SECOND);
    expect(&pane)
        .timeout(LONG)
        .to_have_attribute("data-session-id", SECOND);
    // The old one is gone and does not go on beside it.
    expect(&app.windows().locator(".xterm")).to_have_count(1);

    let keyboard = pane.locator(".xterm-helper-textarea").first();
    expect(&keyboard).timeout(LONG).to_be_attached();
    app.page
        .evaluate("() => { window.electronAPI.sessions.__writeCalls.length = 0; }");
    keyboard.focus();
    app.page.type_text("echo hi");
    let typed_into = || {
        app.page
            .evaluate("() => window.electronAPI.sessions.__writeCalls.at(-1)?.sessionId ?? null")
    };
    poll(typed_into).timeout(LONG).to_be(SECOND);

    // A build for developers writes this when a terminal gets another session and is not made anew.
    settle_frames(&app.page, 2);
    let mut errors = console_errors();
    errors.retain(|text| text.contains("[useTerminal] sessionId changed"));
    assert_eq!(errors, [""; 0]);
}

pub fn removal_while_switching_branch() {
    let app = with_branches().launch();
    open_ready(&app);
    expect(&app.page.get_by_test_id("command-bar-terminal-pane"))
        .timeout(LONG)
        .to_be_attached();
    // The core says that the old terminal is gone before it answers that it has ended it. The window must not take that for an end from
    // outside.
    app.page.evaluate_with(
        "(projectId) => {
          window.electronAPI.sessions.killTransient = async (id) => {
            window.__mockFireRemoved(id, { id, projectId, transient: true, commandTerminalSlot: 'slot-1' }, projectId);
          };
        }",
        MULTI,
    );
    find_develop(&app).click();
    expect_second_session(&app);
    app.expect_windows(1);
}

pub fn branch_while_switching() {
    let mut setup = with_branches();
    setup.after.push(
        "window.__mockPreConfigure((state) => { state.config.git.defaultBaseBranch = 'trunk'; });"
            .to_owned(),
    );
    setup.after.push(script(SECOND_WAITS, &Value::Null));
    let app = setup.launch();
    open_and_see(&app);
    let chip = app.page.get_by_test_id("branch-picker-chip");
    expect(&chip).timeout(LONG).to_contain_text("main");

    find_develop(&app).click();
    poll(|| app.page.evaluate("() => window.__isSecondWaiting"))
        .timeout(LONG)
        .to_be(true);
    // The page has no terminal in between, and still says where the old one was.
    assert!(app.terminals_of(MULTI).is_empty());
    expect(&chip).to_contain_text("main");
    expect(&chip).not().to_contain_text("trunk");

    app.page.evaluate("() => { window.__startSecond(); }");
    let branch = || {
        let entries = app.terminals_of(MULTI).into_iter();
        entries.map(|entry| entry.branch).next().flatten()
    };
    poll(branch).timeout(LONG).to_be(Some("develop".to_owned()));
    expect(&chip).timeout(LONG).to_contain_text("develop");
}

fn refusing_after(count: usize, words: &str) -> Setup {
    Setup {
        after: vec![script(REFUSES_AFTER, &json!([count, words]))],
        ..Setup::numbered()
    }
}

pub fn refused_start() {
    let sentence = r#"The terminal's shell "pwsh" did not start; check it in Settings > Terminal."#;
    let app = refusing_after(0, &refusal("CommandTerminalStartError", sentence)).launch();
    app.toggle();
    part(&app, "start-new").click();
    expect_refusal(
        &app,
        "did not start",
        "Couldn't start Command Terminal",
        sentence,
    );
    // The notice shows that there was a window, so none now means that it has closed.
    app.expect_windows(0);
}

pub fn refused_start_after_a_branch_switch() {
    let sentence = "Command Terminal 1 is already running.";
    let words = refusal("CommandTerminalSlotTakenError", sentence);
    let app = refusing_after(1, &words).launch();
    app.open_with(1);
    // The page has to know the terminal, or the switch would find none to end.
    poll(|| app.terminals_of(MULTI).len())
        .timeout(LONG)
        .to_be(1);
    find_develop(&app).click();
    expect_refusal(
        &app,
        "is already running",
        "Couldn't switch branch",
        sentence,
    );
}
