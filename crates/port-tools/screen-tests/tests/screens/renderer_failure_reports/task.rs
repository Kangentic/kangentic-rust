//! What fails around a task whose agent runs: its window with the terminal, the Browser pane and the changes, its conversation, and the
//! Command Terminal beside it.
use serde_json::{Value, json};

use super::{
    LEAKY, PROJECT, SESSION, USER_TEXT, clear_reports, clear_toasts, close_task_window,
    expect_one_report, expect_reports, expect_toast, fail_call, is_original, no_handler,
    open_running_task, open_task_window, read_reports, task_window, toast_titled,
};
use crate::app::mark_first_output;
use crate::browser_pane::{guest, pane, toggle};
use crate::expect::{expect, poll};
use crate::layout_change::expect_no_frame_hold;
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::steps::set_timeout;
use crate::terminal::{fire_session_data, open_command_terminal};

/// For the long cases: the usual time, and as much again for the start of the page.
const WITH_THE_START: u64 = 30_000;

/// Opens the window of the task, closes it by its keys and opens it anew.
#[track_caller]
fn reopen_task_window(page: &Page) -> Locator {
    let window = open_task_window(page);
    // The keys have to work also from inside a terminal. By then the window listens to them, too.
    window.locator(".xterm-screen").wait_attached(10_000);
    close_task_window(page);
    open_task_window(page)
}

#[track_caller]
fn show_pane(page: &Page) {
    let pane = pane(page);
    if !pane.is_visible() {
        toggle(page).click();
    }
    pane.wait_visible(5_000);
}

#[track_caller]
fn close_pane(page: &Page) {
    page.get_by_test_id("browser-close").click();
    expect(&pane(page)).to_be_hidden();
}

pub fn draft_and_pause_fail() {
    let page = open_running_task();
    let words = no_handler("browser:loadAnnotations");
    fail_call(&page, "browser", "loadAnnotations", "Error", &words);
    page.evaluate(
        "() => {
          window.__discardCalls = [];
          window.electronAPI.browser.discardAnnotations = async (task) => { window.__discardCalls.push(task); };
        }",
    );
    let window = open_task_window(&page);
    show_pane(&page);
    expect_one_report(&page, "browser", "annotations_load", "Error");

    // The pane has no draft now. It may not take that for "the user threw all of it away" and delete the one on disk. What it still has
    // to save it sends as it closes, so there is nothing to wait for.
    close_pane(&page);
    assert_eq!(page.evaluate("() => window.__discardCalls"), json!([]));

    clear_reports(&page);
    clear_toasts(&page);
    let words = no_handler("session:suspend");
    fail_call(&page, "sessions", "suspend", "Error", &words);
    let running =
        window.locator(r#"[data-testid="header-toggle-session-btn"][data-session-state="active"]"#);
    expect(&running).timeout(10_000).to_be_visible();
    window
        .locator(r#"button[aria-label="Pause session"]"#)
        .click();
    expect(&toast_titled(&page, "Couldn't pause session"))
        .timeout(10_000)
        .to_be_visible();
    expect_one_report(&page, "task_detail", "toggle_session", "Error");
}

/// The terminal keeps its old picture until the agent has drawn for the new size. When the resize fails nobody will draw, so it lets go.
pub fn resize_fails() {
    set_timeout(WITH_THE_START);
    let page = open_running_task();
    let window = reopen_task_window(&page);
    clear_toasts(&page);
    window.locator(".xterm-screen").wait_visible(10_000);
    mark_first_output(&page, SESSION);
    expect(&window.get_by_test_id("launch-overlay")).to_have_count(0);

    // A full screen, so that there is a picture to keep.
    let rows: Vec<String> = (0..24)
        .map(|row| format!("{:.<100}", format!("frame text line {row} ")))
        .collect();
    let screen = format!("{}\r\n\u{1b}[?25l", rows.join("\r\n"));
    fire_session_data(&page, SESSION, &screen);
    poll(|| {
        page.evaluate_with(
            "(session) => window.__kangenticTerminalGridRows(session)[0]?.viewportRows
              .some((row) => row.startsWith('frame text line 23')) ?? false",
            SESSION,
        )
    })
    .timeout(8_000)
    .to_be(true);

    // The first sizes have all reached the core once their number stays the same.
    let mut before = None;
    poll(|| {
        let count = page.evaluate("() => window.electronAPI.sessions.__resizeCalls.length");
        let is_settled = before.as_ref() == Some(&count);
        before = Some(count);
        is_settled
    })
    .timeout(8_000)
    .pauses(&[300])
    .to_be(true);

    clear_reports(&page);
    // Only the first one fails, which is that of the kept picture. The terminal would ask again and again if none got through.
    page.evaluate_with(
        "(words) => {
          const { sessions } = window.electronAPI;
          const resize = sessions.resize;
          let hasFailed = false;
          sessions.resize = (...size) => {
            if (hasFailed) return resize.apply(sessions, size);
            hasFailed = true;
            return Promise.reject(new TypeError(words));
          };
        }",
        LEAKY,
    );
    let maximize = page.get_by_test_id("task-detail-maximize");
    maximize.click();
    expect_one_report(&page, "terminal", "frame_hold_answer", "TypeError");
    expect_no_frame_hold(&page, 8_000);
    maximize.click();
    expect_no_frame_hold(&page, 8_000);
}

/// What the page in the pane answers. A Mark click asks what is under it, and a stroke asks how far the page is scrolled. `__guestMode`
/// says which of the two goes wrong: nobody can add a number to a `BigInt`.
const GUEST_THAT_FAILS: &str = "(guest, words) => {
  const mode = { inspect: 'plain', scroll: 'plain' };
  window.__guestMode = mode;
  const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
  const url = 'http://localhost:5173/';
  Object.assign(guest, {
    getURL: () => url,
    canGoBack: () => false,
    canGoForward: () => false,
    capturePage: async () => ({
      toDataURL: () => 'data:image/png;base64,' + png,
      getSize: () => ({ width: 1, height: 1 }),
    }),
    executeJavaScript: async (code) => {
      if (code.includes('captureFingerprint(el) : null')) {
        if (mode.inspect === 'fail') throw new TypeError(words);
        return null;
      }
      if (code.includes('.render(')) return { scrollX: 0, scrollY: 0, width: 800, height: 600, url, items: {} };
      if (code.includes('.scroll()')) return mode.scroll === 'bigint' ? { x: BigInt(1), y: BigInt(1) } : { x: 0, y: 0 };
      return '';
    },
  });
}";

#[track_caller]
fn set_guest_mode(page: &Page, part: &str, mode: &str) {
    page.evaluate_with(
        "([part, mode]) => { window.__guestMode[part] = mode; }",
        [part, mode],
    );
}

pub fn mark_fails() {
    let page = open_running_task();
    // No window is left from before.
    expect(&task_window(&page)).to_be_hidden();
    open_task_window(&page);
    show_pane(&page);
    clear_reports(&page);
    guest(&page).evaluate_with(GUEST_THAT_FAILS, LEAKY);
    let mark = page.get_by_test_id("browser-inspect-toggle");
    let annotation = page.get_by_test_id("annotation-row-1");

    // A pick. The user reads that it failed, and can go on.
    set_guest_mode(&page, "inspect", "fail");
    mark.click();
    expect(&mark).to_have_attribute("aria-pressed", "true");
    let canvas = page.get_by_test_id("browser-overlay").bounding_box();
    page.mouse_click(canvas.x + 120.0, canvas.y + 80.0);
    expect_one_report(&page, "browser", "inspect", "TypeError");
    expect(&page.get_by_test_id("browser-send-error")).to_be_visible();
    expect(&annotation).to_have_count(0);
    expect(&mark).to_have_attribute("aria-pressed", "true");
    set_guest_mode(&page, "inspect", "plain");

    if is_original() {
        clear_reports(&page);
        set_guest_mode(&page, "scroll", "bigint");
        let canvas = page.get_by_test_id("browser-overlay").bounding_box();
        page.mouse_move(canvas.x + 60.0, canvas.y + 120.0);
        page.mouse_down();
        page.mouse_move_in(canvas.x + 150.0, canvas.y + 160.0, 4);
        page.mouse_up();
        expect_one_report(&page, "browser", "stroke_end", "TypeError");
        expect(&annotation).to_have_count(0);
        mark.click();
        expect(&mark).to_have_attribute("aria-pressed", "false");
        set_guest_mode(&page, "scroll", "plain");
    }
    close_pane(&page);
}

pub fn send_fails() {
    let page = open_running_task();
    reopen_task_window(&page);
    show_pane(&page);
    // A page that can be sent.
    guest(&page).evaluate(
        "(guest) => {
          Object.assign(guest, {
            getURL: () => 'http://localhost:5173/',
            canGoBack: () => false,
            canGoForward: () => false,
            capturePage: async () => ({
              toDataURL: () => 'data:image/png;base64,',
              getSize: () => ({ width: 1, height: 1 }),
            }),
            executeJavaScript: async () => '',
          });
        }",
    );
    clear_reports(&page);
    clear_toasts(&page);
    page.evaluate_with(
        "(words) => { window.__mockBrowser?.failCaptureWith(words); }",
        no_handler("browser:captureAndSend"),
    );
    pane(&page).get_by_test_id("browser-send").click();
    expect_toast(&page, "Couldn't send to agent");
    expect_one_report(&page, "browser", "send_to_agent", "Error");
    expect(&page.get_by_test_id("browser-send-error")).to_be_visible();
    close_pane(&page);
}

/// Two new files. The preview of the second one asks for a picture, with a name as a user would give it.
fn changed_files() -> Value {
    let file = |path: &str, insertions: u32, text: String| {
        json!({
            "path": path, "status": "A", "insertions": insertions, "deletions": 0, "binary": false,
            "original": "", "modified": text, "language": "markdown",
        })
    };
    let notes = "# Notes heading\n\n```ts\nconst answer = 42;\n```\n".to_owned();
    let shots = format!("# Shots heading\n\n![{USER_TEXT} diagram](diagram.png)\n");
    json!({ "files": [file("NOTES.md", 5, notes), file("SHOTS.md", 3, shots)] })
}

#[track_caller]
fn choose_file(page: &Page, path: &str) {
    page.locator(&format!(
        r#"[data-testid="changes-file-row"][data-path="{path}"] button"#
    ))
    .first()
    .click();
}

pub fn preview_fails() {
    set_timeout(WITH_THE_START);
    let page = open_running_task();
    let window = reopen_task_window(&page);
    clear_toasts(&page);
    clear_reports(&page);
    // To choose the file loads the part that draws its preview, so that part has to be stopped before.
    let stopped = page.route(
        |request| request.url.contains("markdown-document-pipeline"),
        |route| {
            // It only fails when the page is gone, and then the case tells it.
            let _ = route.abort();
        },
    );
    page.evaluate_with(
        "(files) => { window.__mockGitDiff = files; }",
        changed_files(),
    );
    let button = page.get_by_test_id("diff-markdown-preview");
    let preview = page.get_by_test_id("diff-markdown-preview-content");
    let heading = preview.locator("h1");
    window.get_by_test_id("changes-toggle").click();
    choose_file(&page, "NOTES.md");
    expect(&button).timeout(8_000).to_be_visible();

    // Without that part the text is there all the same.
    button.click();
    expect(&button).to_have_attribute("aria-pressed", "true");
    expect(&heading)
        .timeout(8_000)
        .to_have_text("Notes heading");
    if is_original() {
        expect_one_report(&page, "markdown", "pipeline_load", "TypeError");
    } else {
        expect_reports(&page, &[]);
    }
    page.unroute(stopped);

    if is_original() {
        clear_reports(&page);
        // The preview is made anew. This time the part loads, and the code in the text asks for its colors.
        button.click();
        expect(&button).to_have_attribute("aria-pressed", "false");
        page.evaluate_with(
            "(words) => {
              const { editor } = window.__monaco;
              window.__realColorize = editor.colorize;
              editor.colorize = async () => { throw new TypeError(words); };
            }",
            LEAKY,
        );
        button.click();
        expect(&button).to_have_attribute("aria-pressed", "true");
        expect(&heading)
            .timeout(8_000)
            .to_have_text("Notes heading");
        expect_one_report(&page, "markdown", "code_colorize", "TypeError");
        expect(&preview.locator("pre")).to_contain_text("const answer = 42;");
        page.evaluate("() => { window.__monaco.editor.colorize = window.__realColorize; }");
    }

    // The core answers, and the page cannot read what it says. So only the page knows of it.
    clear_reports(&page);
    page.evaluate("() => { window.electronAPI.git.fileImage = async () => undefined; }");
    choose_file(&page, "SHOTS.md");
    expect(&button).timeout(8_000).to_be_visible();
    if button.get_attribute("aria-pressed").as_deref() != Some("true") {
        button.click();
    }
    expect(&heading)
        .timeout(8_000)
        .to_have_text("Shots heading");
    let error_name = if is_original() {
        "TypeError"
    } else {
        "LinkError"
    };
    expect_one_report(&page, "markdown", "image_load", error_name);
    expect(&preview).to_contain_text(format!("{USER_TEXT} diagram"));
    expect(&preview.locator("img")).to_have_count(0);

    window.get_by_test_id("changes-toggle").click();
    close_task_window(&page);
}

/// The viewer asks for more every 2.5 seconds while the agent runs.
pub fn conversation_fails() {
    set_timeout(45_000);
    let page = open_running_task();
    page.evaluate_with(
        "(session) => { window.__zustandStores.session.getState().setConversationSessionId(session); }",
        SESSION,
    );
    let viewer = page.get_by_test_id("conversation-window");
    let conversation = viewer.get_by_test_id("conversation-view");
    expect(&conversation).to_be_visible();
    clear_reports(&page);
    fail_call(&page, "transcripts", "get", "TypeError", LEAKY);
    poll(|| read_reports(&page).len()).timeout(12_000).to_be(1);
    expect_one_report(&page, "conversation", "live_poll", "TypeError");
    // What it has already stays on the screen.
    expect(&conversation).to_be_visible();
    page.press("Control+Shift+W");
    expect(&viewer).to_have_count(0);
}

/// Which starts of a Command Terminal fail: `none`, `all`, `resume` or, for one on the branch `develop`, `branch`.
#[track_caller]
fn set_spawn_mode(page: &Page, mode: &str) {
    page.evaluate_with("(mode) => { window.__spawnMode = mode; }", mode);
}

#[track_caller]
fn resume(page: &Page, conversation: &str) {
    page.locator(&format!(
        r#"[data-testid="command-terminal-earlier-row"][data-agent-session-id="{conversation}"]"#
    ))
    .right_click();
    page.get_by_test_id("command-terminal-earlier-menu-resume")
        .click();
}

pub fn command_terminal_fails() {
    set_timeout(WITH_THE_START);
    let page = open_running_task();
    page.evaluate_with(
        "([words, project]) => {
          const { sessions } = window.electronAPI;
          const spawn = sessions.spawnTransient;
          window.__spawnMode = 'none';
          sessions.spawnTransient = async (input) => {
            const mode = window.__spawnMode;
            const isRefused = mode === 'all'
              || (mode === 'resume' && Boolean(input.resumeAgentSessionId))
              || (mode === 'branch' && input.branch === 'develop');
            if (isRefused) throw new TypeError(words);
            return spawn(input);
          };
          window.__mockCommandTerminalHistory = {
            [project]: [1, 2].map((hours) => ({
              agentSessionId: `conversation-${hours}`, label: `Conversation ${hours}`, firstPrompt: null, agentName: 'claude',
              endedAt: new Date(Date.now() - hours * 60 * 60 * 1000).toISOString(),
            })),
          };
        }",
        [LEAKY, PROJECT],
    );
    let windows = page.get_by_test_id("command-terminal-window");
    open_command_terminal(&page);
    expect(&windows).to_have_count(1);
    expect(&page.get_by_test_id("command-terminal-earlier-row")).to_have_count(2);

    // A new conversation takes the place of the one that cannot go on.
    set_spawn_mode(&page, "resume");
    resume(&page, "conversation-1");
    expect_toast(&page, "Couldn't resume conversation");
    expect_one_report(&page, "command_terminal", "resume_in_place", "TypeError");
    expect(&windows).to_have_count(1);

    // When that one fails too, the window goes.
    clear_reports(&page);
    clear_toasts(&page);
    set_spawn_mode(&page, "all");
    resume(&page, "conversation-2");
    expect_reports(
        &page,
        &[
            ("command_terminal", "resume_in_place", "TypeError"),
            (
                "command_terminal",
                "start_after_refused_resume",
                "TypeError",
            ),
        ],
    );
    expect(&windows).to_have_count(0);

    clear_reports(&page);
    clear_toasts(&page);
    set_spawn_mode(&page, "none");
    open_command_terminal(&page);
    expect(&windows).to_have_count(1);
    set_spawn_mode(&page, "branch");
    page.get_by_test_id("branch-picker-chip").click();
    page.locator(r#"button:has-text("develop")"#).click();
    expect_toast(&page, "Couldn't switch branch");
    expect_one_report(&page, "command_terminal", "branch_switch", "TypeError");
}
