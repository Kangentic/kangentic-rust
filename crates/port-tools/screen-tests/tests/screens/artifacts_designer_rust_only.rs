//! The Designer draws for a task while its own agent waits. The bar of the Artifacts view and its button tell what the Designer does, and
//! the canvas itself has a sign while it works: an edge and dots in the accent color that breathe. 0.74.0 has neither the sign nor the
//! mark in the bar. Without these, somebody waits for a Designer that asks them something, or the sign stays when nobody works.
//! What each part of the view draws of the sign is in the recording of `kangentic-ui-artifacts`.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use super::artifacts_view::{
    AGENT_BAR, AGENT_BODY, BACK, CARD, FIELD, FIRST, FIT_WIDTH, LINKS, LIVE, LIVE_PAGE, OPENING,
    SECOND, SENDING, SHOW_TIMELINE, SLIDER, TIMELINE, TITLE_BAR, TOGGLE, VIEW, VIEWER, WINDOW,
    click, expect_attribute, expect_gone, expect_pressed, expect_shown, expect_view_stands,
    expect_words, go_live, hold, link_card, live_page_says, original, park_and_show_again, plan,
    press_in_view, send_message, unsaved,
};
use crate::app::fill;
use crate::artifacts::{
    PROJECT, SESSION, TASK, designer, of_task, one, open_task, open_window, push, set_activity,
    set_designer, stub_viewer, two, viewer, window_params,
};
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "the agent bar and the button's Designer badge: its state on the button with the view closed and in the bar with it open, a slide open, a drag that every task remembers, then the task agent, then no agent",
        agent_bar_and_badge,
    ),
    (
        "while the Designer works the canvas has an edge and accent dots, and nothing of it is left once its turn ends",
        sign_of_the_designer,
    ),
    ("a task in a window of its own has the sign too", own_window),
    (
        "a link that opens has the sign, and the line of its live page is cut out of that page while the Designer works",
        edge_on_a_link,
    ),
    (
        "a board that shows the live page of its link has the sign over that page",
        edge_on_a_live_board,
    ),
    (
        "a project switched away from and back to mid-turn has the sign at once, and never fades it in",
        another_project_and_back,
    ),
    (
        "where the canvas's page is a window over the app's, that page draws the edge, and it is not in the picture of a message",
        edge_in_a_window_of_the_canvas,
    ),
]);

/// A Designer of the task with this activity. `is_written_to` says whether somebody sent it a message yet.
fn a_designer(activity: &str, is_written_to: bool) -> String {
    fill(
        include_str!("seeds/artifacts_view_designer.js"),
        &[
            ("ACTIVITY", activity),
            (
                "IS_WRITTEN_TO",
                if is_written_to { "true" } else { "false" },
            ),
        ],
    )
}

const DESIGNER: &str = "sess-design";
/// The mark on the Artifacts button.
const BADGE: &str = "artifacts-designer-state";
const AGENT_PANE: &str = "artifact-agent-terminal-pane";
const TURN_TIME: &str = "artifact-agent-drawer-turn-time";
const BUTTON_WAITING: &str = "Toggle artifacts, Designer waiting";
const BUTTON_WORKING: &str = "Toggle artifacts, Designer working";

/// Changes a session in the page. A null takes the value away.
#[track_caller]
fn patch_session(page: &Page, session: &str, patch: &Value) {
    page.evaluate_with(
        "([id, patch]) => {
          const fields = Object.fromEntries(Object.entries(patch).map(([name, value]) => [name, value ?? undefined]));
          window.__zustandStores.session.setState((state) => ({
            sessions: state.sessions.map((session) => (session.id === id ? { ...session, ...fields } : session)),
          }));
        }",
        json!([session, patch]),
    );
}

#[track_caller]
fn patch_designer(page: &Page, patch: &Value) {
    patch_session(page, DESIGNER, patch);
}

#[track_caller]
fn expect_badge(page: &Page, state: &str) {
    expect_attribute(page, BADGE, "data-badge", state);
}

/// The button names the state of the Designer, also while it has no badge.
#[track_caller]
fn designer_says(page: &Page, name: &str) {
    expect(&page.get_by_test_id(TOGGLE)).to_have_accessible_name(name);
}

fn bar_mark(page: &Page) -> Locator {
    page.get_by_test_id(AGENT_BAR).locator("[data-mark]")
}

#[track_caller]
fn expect_bar_mark(page: &Page, name: &str, tone: &str) {
    expect(&bar_mark(page)).to_have_attribute("data-mark", name);
    expect(&bar_mark(page)).to_have_class(pattern(tone, ""));
}

/// What the Design agent runs on, one pill for each.
fn runs_on(page: &Page) -> Locator {
    page.get_by_test_id("artifact-agent-drawer-runs-on")
        .locator("span")
}

/// The parts follow each other in one window. Each leaves the agent as the next one needs it.
fn agent_bar_and_badge() {
    set_timeout(60_000);
    let page = open_task(&one(), &[&a_designer("idle", false)]);
    badge_with_view_closed(&page);
    badge_on_the_form(&page);

    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    bar_only_when_needed(&page);

    // Once somebody wrote to it, the bar names the agent behind its mark. An open view needs no badge on the button.
    patch_designer(&page, &json!({ "hasUserInput": true }));
    set_activity(&page, DESIGNER, "thinking");
    expect_words(&page, AGENT_BAR, "Designer");
    expect_attribute(&page, AGENT_BAR, "aria-expanded", "false");
    designer_says(&page, BUTTON_WORKING);
    expect_gone(&page, BADGE);
    expect_bar_mark(&page, "agent-working", "text-active");
    set_activity(&page, DESIGNER, "permission");
    expect_bar_mark(&page, "agent-question", "text-attention");
    set_activity(&page, DESIGNER, "idle");
    expect_bar_mark(&page, "agent-idle", "text-attention");
    set_activity(&page, DESIGNER, "thinking");
    expect_bar_mark(&page, "agent-working", "text-active");
    expect_gone(&page, AGENT_BODY);

    // First what it was started with, and then what it says itself.
    expect(&runs_on(&page)).to_have_texts(&["Claude", "haiku", "low", "Bypass"]);
    page.evaluate(
        "() => {
          const model = { id: 'claude-haiku-5-5', displayName: 'Haiku 5.5', effort: 'medium', reportedByAgent: true };
          window.__zustandStores.session.setState((state) => ({
            sessionUsage: { ...state.sessionUsage, 'sess-design': { model } },
          }));
        }",
    );
    expect(&runs_on(&page)).to_have_texts(&["Claude", "Haiku 5.5", "medium", "Bypass"]);

    time_of_a_turn(&page);
    time_in_a_narrow_bar(&page);
    works_from_the_first_message(&page);
    message_to_the_other_agent(&page);
    drawer_and_its_height(&page);
    timeline_above_the_terminal(&page);
    task_agent_takes_the_bar(&page);
    no_agent_left(&page);
}

fn badge_with_view_closed(page: &Page) {
    let toggle = page.get_by_test_id(TOGGLE);
    // Nobody has written to it yet.
    expect_badge(page, "attention");
    expect(&toggle).to_have_accessible_name(BUTTON_WAITING);
    // The tip tells what the button does and its keys, with a Design agent and without one.
    expect(&toggle).to_have_accessible_description(pattern("^Show artifacts", ""));
    let tip = toggle.get_attribute("aria-description").unwrap_or_default();
    set_activity(page, DESIGNER, "thinking");
    expect_badge(page, "running");
    expect(&toggle).to_have_accessible_name(BUTTON_WORKING);
    expect(&toggle).to_have_accessible_description(&tip);
    // Something moves only while something works.
    let animations = || {
        page.get_by_test_id(BADGE)
            .evaluate("(element) => element.getAnimations({ subtree: true }).length")
    };
    poll(animations).to_be(1);
    set_activity(page, DESIGNER, "idle");
    expect_badge(page, "attention");
    poll(animations).to_be(0);
    patch_designer(page, &json!({ "status": "exited" }));
    expect_gone(page, BADGE);
    expect(&toggle).to_have_accessible_name("Toggle artifacts");
    expect(&toggle).to_have_accessible_description(&tip);
    patch_designer(page, &json!({ "status": "running" }));
    expect_badge(page, "attention");
}

/// The form has a bar with a button of its own.
fn badge_on_the_form(page: &Page) {
    let window = page.get_by_test_id(WINDOW);
    window
        .get_by_role(&Role::exactly("button", "Actions"))
        .click();
    page.get_by_role(&Role::of("menu"))
        .get_by_role(&Role::named("button", "Edit"))
        .click();
    // Only the bar of the form has this line.
    let bar = page
        .get_by_test_id(TITLE_BAR)
        .having(&page.get_by_test_id("edit-titlebar-divider"));
    let toggle = bar.get_by_test_id(TOGGLE);
    let badge = bar.get_by_test_id(BADGE);
    expect(&badge).to_have_attribute("data-badge", "attention");
    expect(&toggle).to_have_accessible_name(BUTTON_WAITING);
    set_activity(page, DESIGNER, "thinking");
    expect(&badge).to_have_attribute("data-badge", "running");
    expect(&toggle).to_have_accessible_name(BUTTON_WORKING);
    set_activity(page, DESIGNER, "idle");
    expect(&badge).to_have_attribute("data-badge", "attention");
    window.get_by_role(&Role::named("button", "Cancel")).click();
    expect(&bar).to_have_count(0);
    expect_badge(page, "attention");
}

/// An agent that nobody wrote to has no bar, unless it waits for somebody.
fn bar_only_when_needed(page: &Page) {
    set_designer(page, &designer());
    expect_attribute(page, FIELD, "placeholder", "Send a message to the Designer");
    expect_gone(page, AGENT_BAR);
    designer_says(page, BUTTON_WAITING);
    // It was asked for as the canvas opened, before any message, and again once the task has its work tree.
    let asked_for = || page.evaluate("() => window.__mockArtifactWarms");
    poll(asked_for).to_be(json!([TASK]));
    page.evaluate_with(
        "(id) => {
          window.__zustandStores.board.setState((state) => ({
            tasks: state.tasks.map((task) => (task.id === id ? { ...task, worktree_path: '/mock/worktrees/1' } : task)),
          }));
        }",
        TASK,
    );
    poll(asked_for).to_be(json!([TASK, TASK]));
    set_activity(page, DESIGNER, "permission");
    expect_shown(page, AGENT_BAR);
    designer_says(page, BUTTON_WAITING);
    set_activity(page, DESIGNER, "idle");
    expect_gone(page, AGENT_BAR);
    patch_designer(page, &json!({ "startStalled": true }));
    expect_shown(page, AGENT_BAR);
    patch_designer(page, &json!({ "startStalled": false }));
    expect_gone(page, AGENT_BAR);
}

/// The date of the page this many seconds ago.
#[track_caller]
fn seconds_ago(page: &Page, seconds: u32) -> Value {
    page.evaluate_with(
        "(seconds) => new Date(Date.now() - seconds * 1000).toISOString()",
        seconds,
    )
}

/// Nothing before the first turn, a count while one runs, and then how long it was.
fn time_of_a_turn(page: &Page) {
    let time = page.get_by_test_id(TURN_TIME);
    expect(&time).to_have_count(0);
    // The count goes on while this looks at it.
    patch_designer(
        page,
        &json!({ "designAgentTurnStartedAt": seconds_ago(page, 125) }),
    );
    expect(&time).to_have_text(pattern(r"^2m \d+s$", ""));
    expect(&time).to_have_accessible_description("This turn");
    let first = time.text_content();
    expect(&time).not().to_have_text(first);

    let ended = json!({ "designAgentTurnStartedAt": null, "designAgentLastTurnMs": 760_000 });
    patch_designer(page, &ended);
    expect(&time).to_have_text("12m 40s");
    expect(&time).to_have_accessible_description("Last turn");

    let began = seconds_ago(page, 0);
    patch_designer(
        page,
        &json!({ "designAgentTurnStartedAt": began, "designAgentLastTurnMs": null }),
    );
    expect(&time).to_have_text(pattern(r"^\d+s$", ""));
    expect(&time).to_have_accessible_description("This turn");
    patch_designer(page, &ended);
}

/// Where the pills and the time are in the bar.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BarParts {
    pills_width: f64,
    gap: f64,
    time_width: f64,
    room_after: f64,
}

/// The time stands right after the pills. In a narrow bar they give way, and it stays whole.
fn time_in_a_narrow_bar(page: &Page) {
    let bar = page.get_by_test_id(AGENT_BAR);
    let measure = || -> BarParts {
        let parts = bar.evaluate(
            r#"(element) => {
              const box = (id) => {
                const found = element.querySelector(`[data-testid="${id}"]`);
                if (!found) throw new Error(`no ${id}`);
                return found.getBoundingClientRect();
              };
              const pills = box('artifact-agent-drawer-runs-on');
              const time = box('artifact-agent-drawer-turn-time');
              return {
                pillsWidth: pills.width, gap: time.left - pills.right, timeWidth: time.width,
                roomAfter: element.getBoundingClientRect().right - time.right,
              };
            }"#,
        );
        serde_json::from_value(parts).expect("the page says where they are")
    };
    let wide = measure();
    assert!(wide.gap > 4.0, "{wide:?}");
    assert!(wide.gap < 8.0, "{wide:?}");
    bar.evaluate("(element) => { element.style.width = '300px'; }");
    let narrow = measure();
    assert!(
        narrow.pills_width < wide.pills_width - 1.0,
        "{wide:?}, {narrow:?}"
    );
    assert!(
        (narrow.time_width - wide.time_width).abs() < 1.0,
        "{wide:?}, {narrow:?}"
    );
    assert!(narrow.room_after > 0.0, "{narrow:?}");
    bar.evaluate("(element) => { element.style.width = ''; }");
}

/// Holds the next message back until `let_message_through`. Then the agent of this session has it.
#[track_caller]
fn hold_message(page: &Page, session: &str) {
    page.evaluate_with(
        "(sessionId) => {
          const gate = new Promise((resolve) => { window.__openSendGate = resolve; });
          window.__sentArtifact = null;
          window.electronAPI.localArtifacts.send = async (_taskId, input, projectId) => {
            window.__sentArtifact = { artifactId: input.artifactId, projectId };
            await gate;
            return { outcome: 'sent', sessionId };
          };
        }",
        session,
    );
}

#[track_caller]
fn let_message_through(page: &Page) {
    page.evaluate("() => { window.__openSendGate(); }");
}

/// The core says that the turn which read that message has ended.
#[track_caller]
fn end_turn_of_message(page: &Page, session: &str) {
    page.evaluate_with(
        "([taskId, sessionId]) => {
          window.__mockEndArtifactBuild({ ...window.__sentArtifact, taskId, sessionId });
        }",
        [TASK, session],
    );
}

/// The names that the Artifacts button had since somebody began to look.
#[track_caller]
fn names_seen(page: &Page) -> Value {
    page.evaluate("() => window.__namesSeen")
}

/// It works from the moment the first message is sent, and does not wait for somebody before that.
fn works_from_the_first_message(page: &Page) {
    set_activity(page, DESIGNER, "idle");
    designer_says(page, BUTTON_WAITING);
    patch_designer(page, &json!({ "hasUserInput": false }));
    expect_gone(page, AGENT_BAR);
    hold_message(page, DESIGNER);
    send_message(page, "Bigger title");
    expect_shown(page, AGENT_BAR);
    designer_says(page, BUTTON_WORKING);
    expect_attribute(page, FIELD, "placeholder", "Sending");
    // Its activity still is that of one who waits, and the mark says that it works all the same.
    expect_bar_mark(page, "agent-working", "text-active");
    expect(&bar_mark(page)).to_have_accessible_name("Working");
    // A question of its own still shows.
    set_activity(page, DESIGNER, "permission");
    designer_says(page, BUTTON_WAITING);
    set_activity(page, DESIGNER, "idle");
    designer_says(page, BUTTON_WORKING);

    // From here on a single frame in which it waits is a fault. The name of the button tells of it, because the button stays when
    // its mark is drawn anew.
    page.get_by_test_id(TOGGLE).evaluate(
        "(element) => {
          window.__namesSeen = [];
          new MutationObserver(() => { window.__namesSeen.push(element.getAttribute('aria-label') ?? ''); })
            .observe(element, { attributes: true, attributeFilter: ['aria-label'] });
        }",
    );
    // The core says that somebody wrote to it before it answers the send.
    patch_designer(page, &json!({ "hasUserInput": true }));
    let_message_through(page);
    expect_gone(page, SENDING);
    set_activity(page, DESIGNER, "thinking");
    designer_says(page, BUTTON_WORKING);
    assert_eq!(names_seen(page), json!([]));

    set_activity(page, DESIGNER, "idle");
    end_turn_of_message(page, DESIGNER);
    designer_says(page, BUTTON_WAITING);
    set_activity(page, DESIGNER, "thinking");
    set_designer(page, &Value::Null);
}

/// Without a Design agent chosen a message goes to the task's agent, and the one that runs goes on waiting.
fn message_to_the_other_agent(page: &Page) {
    set_activity(page, DESIGNER, "idle");
    designer_says(page, BUTTON_WAITING);
    // What looks at the name of the button is still there.
    page.evaluate("() => { window.__namesSeen = []; }");
    hold_message(page, SESSION);
    send_message(page, "Smaller title");
    expect_shown(page, SENDING);
    poll(|| page.evaluate("() => window.__sentArtifact")).until(|sent| !sent.is_null());
    designer_says(page, BUTTON_WAITING);
    // It was still on its way during that look.
    expect_shown(page, SENDING);
    let_message_through(page);
    expect_gone(page, SENDING);
    designer_says(page, BUTTON_WAITING);
    assert_eq!(names_seen(page), json!([]));
    end_turn_of_message(page, SESSION);
    set_activity(page, DESIGNER, "thinking");
    designer_says(page, BUTTON_WORKING);
    // The field names who takes the message, and that is not the Designer that works.
    expect_attribute(
        page,
        FIELD,
        "placeholder",
        "Send a message to the task's agent",
    );
}

/// The terminal opens below the bar. Its height is one for all tasks.
fn drawer_and_its_height(page: &Page) {
    let height = || {
        page.get_by_test_id(AGENT_BODY)
            .evaluate("(element) => Math.round(element.getBoundingClientRect().height)")
    };
    click(page, AGENT_BAR);
    expect_attribute(page, AGENT_BAR, "aria-expanded", "true");
    expect_attribute(page, AGENT_PANE, "data-session-id", DESIGNER);
    poll(height).to_be(280);

    let (x, y) = page
        .get_by_test_id("artifact-agent-drawer-resize")
        .bounding_box()
        .middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_move_in(x, y - 60.0, 4);
    // In the app the canvas is a page of its own, which would take the mouse that is over it. So a shield has to lie there.
    let under_mouse = || {
        page.evaluate_with(
            "([x, y]) => document.elementFromPoint(x, y)?.getAttribute('data-testid') ?? null",
            [x, y - 60.0],
        )
    };
    let shield = "artifact-agent-drawer-resize-shield";
    poll(under_mouse).to_be(shield);
    page.mouse_move_in(x, y - 100.0, 4);
    page.mouse_up();
    expect_gone(page, shield);
    poll(height).to_be(380);
    poll(|| {
        page.evaluate(
            "() => window.__zustandStores.config.getState().config.artifacts?.drawerHeight ?? null",
        )
    })
    .to_be(380);

    click(page, AGENT_BAR);
    expect_gone(page, AGENT_BODY);
    expect_attribute(page, AGENT_BAR, "aria-expanded", "false");
    click(page, AGENT_BAR);
    poll(height).to_be(380);
}

/// Above a high terminal there is no room for the pictures of the Timeline.
fn timeline_above_the_terminal(page: &Page) {
    stub_viewer(page);
    click(page, SHOW_TIMELINE);
    expect_attribute(page, SLIDER, "aria-valuetext", "v3");
    expect_gone(page, "artifact-timeline-card");
    page.get_by_test_id(AGENT_PANE)
        .locator(".xterm-helper-textarea")
        .focus();
    // A click takes the keyboard from the terminal.
    click(page, SLIDER);
    expect_attribute(page, SLIDER, "aria-valuetext", "v2");
    page.press("ArrowLeft");
    expect_attribute(page, SLIDER, "aria-valuetext", "v1");
    page.get_by_test_id("artifact-timeline-prompt-text")
        .click_with(Click {
            count: 2,
            position: Some((20.0, 12.0)),
            ..Click::default()
        });
    let marked = page.evaluate("() => window.getSelection()?.toString().trim()");
    assert_ne!(marked, "", "the prompt cannot be marked");
    page.press("Escape");
    expect_gone(page, TIMELINE);
}

fn task_agent_takes_the_bar(page: &Page) {
    designer_says(page, BUTTON_WORKING);
    patch_designer(page, &json!({ "status": "exited" }));
    designer_says(page, "Toggle artifacts");
    expect(&bar_mark(page)).to_have_count(0);
    expect_words(page, AGENT_BAR, "Task's agent");
    expect_gone(page, TURN_TIME);
    expect(&runs_on(page)).to_have_texts(&["Claude"]);
    expect_attribute(page, AGENT_BAR, "aria-expanded", "false");
    expect_gone(page, AGENT_BODY);
    click(page, AGENT_BAR);
    expect_attribute(page, AGENT_PANE, "data-session-id", SESSION);
}

fn no_agent_left(page: &Page) {
    patch_session(page, SESSION, &json!({ "status": "exited" }));
    expect_gone(page, "artifact-agent-drawer");
    expect_words(
        page,
        "artifact-no-agent",
        "Set up an agent to draw or send notes",
    );
    // Nobody can mark anything now, and the keys for the zoom still work.
    expect_pressed(page, FIT_WIDTH, false);
    press_in_view(page, "4");
    expect_pressed(page, FIT_WIDTH, true);
    // Also in the canvas, which is told of those keys and of no tool's.
    let sent_keys = || {
        page.evaluate(
            "() => {
              const sent = window.__viewerStub.toolKeys.at(-1);
              if (sent === undefined) return 'none sent';
              const { combos, zoom } = JSON.parse(sent);
              return { combos, zoom };
            }",
        )
    };
    poll(sent_keys).to_be(json!({
        "combos": {}, "zoom": { "reset": "3", "width": "4", "view": "5" },
    }));
    click(page, "artifact-choose-agent");
    let settings = || {
        page.evaluate(
            "() => {
              const { settingsOpen, lastSettingsTab } = window.__zustandStores.config.getState();
              return { settingsOpen, lastSettingsTab };
            }",
        )
    };
    poll(settings).to_be(json!({ "settingsOpen": true, "lastSettingsTab": "artifacts" }));
}

const EDGE: &str = "artifacts-designer-edge";
const DOTS: &str = "artifacts-designer-dots";
const CANVAS: &str = "artifacts-overview-canvas";
/// Both parts of the sign are layers of this class.
const LAYER: &str = ".kng-designer-sign";
const PLACEHOLDER_WORKING: &str = "Designer is working. Send a message";
const PLACEHOLDER_QUIET: &str = "Send a message to the Designer";

/// Each layer of the sign: how opaque it is, and what moves in it.
#[track_caller]
fn sign(page: &Page) -> Value {
    page.evaluate_with(
        "(layer) => [...document.querySelectorAll(layer)].map((element) => ({
          opacity: Number(getComputedStyle(element).opacity),
          moving: element.getAnimations({ subtree: true }).map((animation) => animation.constructor.name),
        }))",
        LAYER,
    )
}

/// So many layers that are all like this.
fn layers(count: usize, opacity: u32, moving: &[&str]) -> Value {
    vec![json!({ "opacity": opacity, "moving": moving }); count].into()
}

/// The breath is in the `::before` of a layer, so the layer itself stays at full strength.
const BREATHES: &[&str] = &["CSSAnimation"];
/// An open artifact has the edge in two layers. Its dots are in the page of the canvas.
const OF_ARTIFACT: usize = 2;
const OF_OVERVIEW: usize = 3;

#[track_caller]
fn expect_sign(page: &Page, opacity: u32, moving: &[&str]) {
    poll(|| sign(page)).to_be(layers(OF_ARTIFACT, opacity, moving));
}

/// The parts follow each other in one window. Each leaves the Designer at work.
fn sign_of_the_designer() {
    set_timeout(60_000);
    let page = open_task(&two(), &[&a_designer("thinking", true)]);
    set_designer(&page, &designer());
    set_activity(&page, SESSION, "idle");

    // A view that is opened meanwhile has the sign at once.
    click(&page, TOGGLE);
    expect(&page.get_by_test_id(EDGE)).to_be_attached();
    expect(&page.get_by_test_id(DOTS)).to_be_attached();
    assert_eq!(sign(&page), layers(OF_OVERVIEW, 1, BREATHES));
    expect_in_step(&page, OF_OVERVIEW);
    dots_move_with_the_canvas(&page);

    // The one with three versions, for the Timeline.
    page.get_by_test_id(CARD)
        .having_text("Pricing page")
        .click();
    expect_attribute(&page, FIELD, "placeholder", PLACEHOLDER_WORKING);
    assert_eq!(sign(&page), layers(OF_ARTIFACT, 1, BREATHES));
    edge_takes_no_click(&page);
    edge_beside_terminal_and_timeline(&page);
    pause_button_is_quiet(&page);
    canvas_page_is_told(&page);
    breath_under_the_fade(&page);
    sign_without_animations(&page);
    sign_with_less_motion(&page);
    sign_ends_with_the_turn(&page);
    notes_come_before_the_designer(&page);
}

/// The dots in the accent color lie on the gray ones, wherever somebody moves the canvas.
fn dots_move_with_the_canvas(page: &Page) {
    let place = |id: &str, part: &str| {
        page.get_by_test_id(id).evaluate_with(
            "(element, part) => getComputedStyle(element, part || undefined).backgroundPosition",
            part,
        )
    };
    // The pointer goes to where the canvas is once it has slid in.
    expect_view_stands(page);
    let before = place(DOTS, "::before");
    let (x, y) = page.get_by_test_id(CANVAS).bounding_box().middle();
    page.mouse_move(x, y);
    // At 100% all cards fit, and there is nowhere to go.
    page.key_down("Control");
    page.mouse_wheel(0.0, -200.0);
    page.key_up("Control");
    poll(|| place(DOTS, "::before")).until(|now| *now != before);
    poll(|| place(DOTS, "::before") == place(CANVAS, "")).to_be(true);
}

fn edge_takes_no_click(page: &Page) {
    let over = page.get_by_test_id(EDGE).evaluate(
        r#"(element) => {
          const box = element.getBoundingClientRect();
          const isSign = (x, y) => {
            const hit = document.elementFromPoint(x, y);
            return hit === null || hit.closest('.kng-designer-sign') !== null;
          };
          const boxOf = (id) => document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect();
          const frame = boxOf('artifact-viewer-frame');
          return {
            isHit: isSign(box.left + 1, box.top + box.height / 2) || isSign(box.left + box.width / 2, box.top + box.height / 2),
            coversCanvas: Math.abs(frame.width - box.width) < 1 && Math.abs(frame.height - box.height) < 1,
            endsAboveBar: box.bottom <= boxOf('artifact-agent-drawer-handle').top + 1,
          };
        }"#,
    );
    assert_eq!(
        over,
        json!({ "isHit": false, "coversCanvas": true, "endsAboveBar": true })
    );
    click(page, FIELD);
    expect(&page.get_by_test_id(FIELD)).to_be_focused();
}

fn edge_beside_terminal_and_timeline(page: &Page) {
    let gap_to_bar = || {
        let edge = page.get_by_test_id(EDGE).bounding_box();
        let bar = page.get_by_test_id(AGENT_BAR).bounding_box();
        (edge.y + edge.height - bar.y).abs()
    };
    click(page, AGENT_BAR);
    expect_attribute(page, AGENT_BAR, "aria-expanded", "true");
    // The gap is as small before the terminal comes up, so that comes first here too.
    poll(|| page.get_by_test_id(AGENT_BODY).bounding_box().height).until(|height| *height > 279.0);
    poll(gap_to_bar).until(|gap| *gap < 6.0);
    click(page, AGENT_BAR);
    // The gap is as small before the terminal goes down, so its end comes first.
    expect_gone(page, AGENT_BODY);
    poll(gap_to_bar).until(|gap| *gap < 6.0);

    stub_viewer(page);
    click(page, SHOW_TIMELINE);
    expect_shown(page, TIMELINE);
    let edge = page.get_by_test_id(EDGE).bounding_box();
    let timeline = page.get_by_test_id(TIMELINE).bounding_box();
    assert!(timeline.y + timeline.height < edge.y + edge.height);
    assert!(timeline.x > edge.x);
    let (x, y) = timeline.middle();
    let is_on_top = page.evaluate_with(
        r#"([x, y]) => document.elementFromPoint(x, y).closest('[data-testid="artifact-timeline"]') !== null"#,
        [x, y],
    );
    assert_eq!(is_on_top, true);
    assert_eq!(sign(page), layers(OF_ARTIFACT, 1, BREATHES));
    page.press("Escape");
    expect_gone(page, TIMELINE);
}

/// The mark of the button that pauses the task.
#[track_caller]
fn expect_pause_tone(page: &Page, tone: &str) {
    let mark = page
        .get_by_test_id("header-toggle-session-btn")
        .locator("[data-mark]");
    expect(&mark).to_have_class(pattern(tone, ""));
}

/// It is gray while only the Designer works, and has the color of a wait when the task's own agent asks something.
fn pause_button_is_quiet(page: &Page) {
    let quiet = "text-fg-muted";
    expect_pause_tone(page, quiet);
    set_activity(page, DESIGNER, "permission");
    expect_attribute(page, FIELD, "placeholder", PLACEHOLDER_QUIET);
    expect_pause_tone(page, quiet);
    set_activity(page, DESIGNER, "thinking");
    set_activity(page, SESSION, "permission");
    expect_pause_tone(page, "text-attention");
    set_activity(page, SESSION, "thinking");
    expect_pause_tone(page, "text-active");
    set_activity(page, SESSION, "idle");
    expect_pause_tone(page, quiet);
}

/// What the page of the canvas was told each time: whether the Designer works, and whether it should stand still.
#[track_caller]
fn told(page: &Page) -> Vec<String> {
    page.read("() => window.__viewerStub.designerCalls", ())
}

#[track_caller]
fn expect_told(page: &Page, wanted: &str) {
    poll(|| told(page).pop()).until(|last| last.as_deref() == Some(wanted));
}

fn canvas_page_is_told(page: &Page) {
    expect_told(page, "true, false");
    set_activity(page, DESIGNER, "idle");
    expect_told(page, "false, false");
    set_activity(page, DESIGNER, "thinking");
    expect_told(page, "true, false");
    // Only the page is another one, as after a crash.
    let before = told(page).len();
    page.get_by_test_id(VIEWER)
        .dispatch_event("dom-ready", &json!({}));
    poll(|| told(page).split_off(before)).to_be(["true, false"]);

    let accent: String = page.read(
        "() => getComputedStyle(document.documentElement).getPropertyValue('--color-accent').trim()",
        (),
    );
    assert_ne!(accent, "");
    let in_address = page
        .get_by_test_id(VIEWER)
        .evaluate("(element) => new URL(element.getAttribute('src')).searchParams.get('accent')");
    assert_eq!(in_address, accent);
    let in_theme = format!(r#""accent":"{accent}""#);
    poll(|| viewer(page, "themeCalls")).until(|calls| {
        let last = calls.as_array().and_then(|calls| calls.last()?.as_str());
        last.is_some_and(|last| last.contains(&in_theme))
    });
}

/// Changes what the Designer does and reads the layers one frame after they know of it. All of it is in the page, because a question
/// from here could come after the fade.
#[track_caller]
fn change_and_read(page: &Page, activity: &str) -> Value {
    page.evaluate_with(
        "async ([session, activity, layer]) => {
          window.__zustandStores.session.setState((state) => ({
            sessionActivity: { ...state.sessionActivity, [session]: activity },
          }));
          const layers = () => [...document.querySelectorAll(layer)];
          const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
          const wanted = String(activity === 'thinking');
          for (let count = 0; count < 20 && layers().some((one) => one.dataset.working !== wanted); count += 1) await frame();
          await frame();
          return layers().map((one) => {
            const moving = one.getAnimations({ subtree: true });
            return {
              working: one.dataset.working,
              isBreathing: moving.some((animation) => animation instanceof CSSAnimation),
              isFading: moving.some((animation) => animation instanceof CSSTransition),
            };
          });
        }",
        [DESIGNER, activity, LAYER],
    )
}

fn breath_under_the_fade(page: &Page) {
    let going = json!({ "working": "false", "isBreathing": true, "isFading": true });
    assert_eq!(change_and_read(page, "idle"), json!([going, going]));
    expect_sign(page, 0, &[]);
    fade_in_has_a_start_of_its_own(page);
    expect_sign(page, 1, BREATHES);
}

/// Only the breath is put in step. A fade that got the start of the breath would jump. This one is slow, so that it still runs when it
/// is read.
fn fade_in_has_a_start_of_its_own(page: &Page) {
    let are_own = page.evaluate_with(
        "async ([session, layer]) => {
          const slow = document.createElement('style');
          slow.textContent = `${layer} { transition-duration: 60s !important; }`;
          document.head.append(slow);
          window.__zustandStores.session.setState((state) => ({
            sessionActivity: { ...state.sessionActivity, [session]: 'thinking' },
          }));
          const layers = () => [...document.querySelectorAll(layer)];
          const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
          for (let count = 0; count < 20 && layers().some((one) => one.dataset.working !== 'true'); count += 1) await frame();
          await frame();
          const are = await Promise.all(layers().map(async (one) => {
            const moving = one.getAnimations({ subtree: true });
            const breath = moving.find((animation) => animation instanceof CSSAnimation);
            const fade = moving.find((animation) => animation instanceof CSSTransition);
            if (!breath || !fade) return 'not both';
            await Promise.all([breath.ready, fade.ready]);
            const isOwn = fade.startTime !== breath.startTime;
            fade.finish();
            return isOwn;
          }));
          slow.remove();
          return are;
        }",
        [DESIGNER, LAYER],
    );
    assert_eq!(are_own, json!([true, true]));
}

/// Each breath began a whole number of breaths after 1970, as it does on the page of the canvas.
#[track_caller]
fn expect_in_step(page: &Page, count: usize) {
    // How far off each one is, in milliseconds.
    let off_beat = || -> Vec<f64> {
        page.read(
            "(layer) => [...document.querySelectorAll(layer)].map((one) => {
              const breath = one.getAnimations({ subtree: true }).find((animation) => animation instanceof CSSAnimation);
              if (typeof breath?.startTime !== 'number') return 5000;
              const past = (performance.timeOrigin + breath.startTime) % 5000;
              return Math.min(past, 5000 - past);
            })",
            LAYER,
        )
    };
    poll(off_beat).until(|off| off.len() == count && off.iter().all(|one| *one < 5.0));
}

#[track_caller]
fn set_animations(page: &Page, are_on: bool) {
    page.evaluate_with(
        "(animationsEnabled) => {
          window.__zustandStores.config.setState(({ config }) => ({ config: { ...config, animationsEnabled } }));
        }",
        are_on,
    );
}

/// The same sign, and it stands still. One that began so breathes in step with the page of the canvas once animations are on.
fn sign_without_animations(page: &Page) {
    set_animations(page, false);
    expect_sign(page, 1, &[]);
    expect_told(page, "true, true");

    set_activity(page, DESIGNER, "idle");
    // All of it is gone, so that the breath below is a new one.
    expect(&page.locator(".kng-designer-sign[data-breathes]")).to_have_count(0);
    set_activity(page, DESIGNER, "thinking");
    expect_sign(page, 1, &[]);
    set_animations(page, true);
    expect_told(page, "true, false");
    expect_in_step(page, OF_ARTIFACT);
}

/// The web demo hears this wish from the browser of its visitor.
fn sign_with_less_motion(page: &Page) {
    let wish = |reduced_motion: &str| {
        page.emulate_media(&Media {
            reduced_motion: reduced_motion.to_owned(),
            ..Media::default()
        });
    };
    wish("reduce");
    expect_sign(page, 1, &[]);
    let gone = json!({ "working": "false", "isBreathing": false, "isFading": false });
    assert_eq!(change_and_read(page, "idle"), json!([gone, gone]));
    set_activity(page, DESIGNER, "thinking");
    wish("no-preference");
    expect_sign(page, 1, BREATHES);
}

fn sign_ends_with_the_turn(page: &Page) {
    for activity in ["permission", "idle"] {
        set_activity(page, DESIGNER, "thinking");
        expect_attribute(page, FIELD, "placeholder", PLACEHOLDER_WORKING);
        expect_sign(page, 1, BREATHES);
        set_activity(page, DESIGNER, activity);
        expect_attribute(page, FIELD, "placeholder", PLACEHOLDER_QUIET);
        // Then nothing moves.
        expect_sign(page, 0, &[]);
    }
    // Nobody works now, so the button that pauses waits for somebody again.
    expect_pause_tone(page, "text-attention");

    // The task's own agent never makes the sign.
    set_activity(page, SESSION, "thinking");
    expect_pause_tone(page, "text-active");
    assert_eq!(sign(page), layers(OF_ARTIFACT, 0, &[]));
    expect_attribute(page, FIELD, "placeholder", PLACEHOLDER_QUIET);
}

/// With a note at hand the field asks for a message to it, also while the Designer works.
fn notes_come_before_the_designer(page: &Page) {
    set_activity(page, DESIGNER, "thinking");
    expect_attribute(page, FIELD, "placeholder", PLACEHOLDER_WORKING);
    push(
        page,
        &json!({
            "type": "stroke", "board": 0, "boardTitle": "Pricing", "points": [{ "x": 10, "y": 300 }, { "x": 110, "y": 340 }],
            "boardWidth": 1280, "boardHeight": 800,
        }),
    );
    let note = page.get_by_test_id("artifact-mark-note-input");
    note.fill("Make the line blue");
    note.press("Enter");
    expect_attribute(page, FIELD, "placeholder", "Add a message");
}

fn own_window() {
    let params = window_params(&[("artifactsView", json!(true))]);
    let page = open_window(&two(), &params, &[], &[&a_designer("thinking", true)]);
    expect_attribute(&page, EDGE, "data-working", "true");
    expect(&bar_mark(&page)).to_have_attribute("data-mark", "agent-working");
    expect_gone(&page, BADGE);
}

/// A live page covers the canvas and the edge on it. It is another site's, so the app draws a line of its own and cuts the place of it
/// out of that page's window.
fn edge_on_a_link() {
    let page = open_task(&json!({}), &[LINKS, &a_designer("thinking", true)]);
    click(&page, TOGGLE);
    hold(&page, FIRST);
    link_card(&page, FIRST).click();
    let opening = page.get_by_test_id(OPENING);
    for part in [EDGE, DOTS] {
        expect(&opening.get_by_test_id(part)).to_have_attribute("data-working", "true");
    }
    click(&page, BACK);

    // The copy that is held back never ends. The other link cannot be opened, so its live page comes.
    plan(&page, SECOND, &json!({ "unopened": true }));
    link_card(&page, SECOND).click();
    let edge = page.get_by_test_id(LIVE).get_by_test_id(EDGE);
    expect(&edge).to_have_attribute("data-working", "true");
    page.get_by_test_id(LIVE_PAGE)
        .evaluate("(element) => { element.placed = (place) => { window.__livePlace = place; }; }");
    live_page_says(
        &page,
        &json!([{ "name": "did-navigate" }, { "name": "dom-ready" }, { "name": "did-stop-loading" }]),
    );
    // Each side of the page that has a cut as thin as the line along all of it.
    let sides = || {
        page.evaluate_with(
            "(live) => {
              const place = window.__livePlace;
              if (!place?.isShown) return 'hidden';
              const box = document.querySelector(`[data-testid=\"${live}\"]`).getBoundingClientRect();
              const near = (one, other) => Math.abs(one - other) < 1;
              const across = place.cuts.filter(([x, , width, height]) => near(height, 2) && near(x, box.left) && near(width, box.width));
              const down = place.cuts.filter(([, , width, height]) => near(width, 2) && height > box.height - 6);
              return {
                top: across.some(([, y]) => near(y, box.top)),
                bottom: across.some(([, y]) => near(y + 2, box.bottom)),
                left: down.some(([x]) => near(x, box.left)),
                right: down.some(([x]) => near(x + 2, box.right)),
              };
            }",
            LIVE_PAGE,
        )
    };
    let all =
        |is_cut: bool| json!({ "top": is_cut, "bottom": is_cut, "left": is_cut, "right": is_cut });
    poll(sides).to_be(all(true));
    // Once nobody works, the page is whole again.
    set_activity(&page, DESIGNER, "idle");
    expect(&edge).to_have_attribute("data-working", "false");
    poll(sides).to_be(all(false));
    set_activity(&page, DESIGNER, "thinking");
    poll(sides).to_be(all(true));
}

/// The live page of a board covers the edge that is on the canvas.
fn edge_on_a_live_board() {
    let checkout = original("web", Some("https://example.com/checkout"));
    let page = open_task(
        &of_task(&[unsaved("art-signin", "Checkout", &checkout)]),
        &[&a_designer("thinking", true)],
    );
    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    stub_viewer(&page);
    go_live(&page);
    let edge = page.get_by_test_id(LIVE).get_by_test_id(EDGE);
    expect(&edge).to_have_attribute("data-working", "true");
    set_activity(&page, DESIGNER, "idle");
    expect(&edge).to_have_attribute("data-working", "false");
}

/// What the app draws over a page that is a window is not seen. The app's page cannot tell that by itself, so a test says it.
fn edge_in_a_window_of_the_canvas() {
    set_timeout(45_000);
    let page = open_task(&one(), &[&a_designer("thinking", true)]);
    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    expect_attribute(&page, EDGE, "data-working", "true");
    canvas_becomes_a_window(&page);
    expect_told(&page, "true, false");
    // A page that loads again is a new one.
    page.get_by_test_id(VIEWER)
        .dispatch_event("dom-ready", &json!({}));
    poll(|| viewer(&page, "edgeCalls")).to_be(json!(["true", "true"]));

    let expect_picture_of = |message: &str| {
        page.evaluate("() => { window.__viewerStub.picture.length = 0; }");
        send_message(&page, message);
        poll(|| viewer(&page, "picture")).to_be(json!([
            "edge false",
            "showMarks",
            "capture",
            "edge true",
            "returnFromMarks"
        ]));
        expect_gone(&page, EDGE);
    };
    expect_picture_of("Bigger title");
    // The edge comes back after a picture that failed, too.
    page.evaluate("() => { window.__isPictureRefused = true; }");
    expect_picture_of("Smaller title");

    // A hidden window has no canvas. Once it shows again the app has the edge, until the new page draws it.
    park_and_show_again(&page);
    expect_attribute(&page, EDGE, "data-working", "true");
    canvas_becomes_a_window(&page);

    // With its last version deleted there is no page of a canvas that could draw the edge, so the app does again.
    page.evaluate_with(
        "async ([task, project]) => {
          for (const version of [1, 2, 3]) {
            await window.electronAPI.localArtifacts.deleteVersion(task, 'art-pricing', version, project);
          }
        }",
        [TASK, PROJECT],
    );
    expect_words(&page, VIEW, "This artifact has no versions left.");
    expect_attribute(&page, EDGE, "data-working", "true");

    // The overview is the app's own page.
    click(&page, BACK);
    expect(&page.get_by_test_id(EDGE)).to_be_attached();
}

/// From here on the page of the canvas says that it is a window, and draws the edge. The app then has none, or a still picture of the
/// canvas, which has the edge of that page, would get a second one.
#[track_caller]
fn canvas_becomes_a_window(page: &Page) {
    page.get_by_test_id(VIEWER).evaluate(
        "(element) => {
          element.isOwnWindow = () => true;
          element.capturePage = () => {
            window.__viewerStub.picture.push('capture');
            if (window.__isPictureRefused) return Promise.reject(new Error('no picture'));
            return Promise.resolve({ toDataURL: () => 'data:image/png;base64,AAAA', getSize: () => ({ width: 1, height: 1 }) });
          };
        }",
    );
    stub_viewer(page);
    poll(|| viewer(page, "edgeCalls")).to_be(json!(["true"]));
    expect_gone(page, EDGE);
}

const OTHER: &str = "proj-other";
/// A second project. A task that names none is on every board of the stand-in core.
const OTHER_PROJECT: &str = "window.__mockPreConfigure((state) => {
  const now = new Date().toISOString();
  for (const task of state.tasks) task.projectId = 'proj-artifacts-view';
  state.projects.push({
    id: 'proj-other', name: 'Other', path: '/mock/other', github_url: null, default_agent: 'claude', last_opened: now, created_at: now,
  });
  return { currentProjectId: 'proj-artifacts-view' };
});";

#[track_caller]
fn open_project(page: &Page, project: &str) {
    page.evaluate_with(
        "async (id) => { await window.__zustandStores.project.getState().openProject(id); }",
        project,
    );
}

/// Notes the sign in every frame from now on. A fade of 200 ms would be over before anybody asks.
#[track_caller]
fn watch_sign(page: &Page) {
    page.evaluate_with(
        "(layer) => {
          const isWatching = window.__signSeen !== undefined;
          window.__signSeen = { frames: 0, faded: 0, fades: 0 };
          if (isWatching) return;
          const look = () => {
            for (const element of document.querySelectorAll(layer)) {
              const seen = window.__signSeen;
              seen.frames += 1;
              if (Number(getComputedStyle(element).opacity) < 1) seen.faded += 1;
              seen.fades += element.getAnimations().filter((animation) => animation instanceof CSSTransition).length;
            }
            requestAnimationFrame(look);
          };
          requestAnimationFrame(look);
        }",
        LAYER,
    );
}

/// It was there at full strength in each of them.
#[track_caller]
fn expect_sign_at_once(page: &Page) {
    let seen = poll(|| page.evaluate("() => window.__signSeen"))
        .until(|seen| seen["frames"].as_u64() > Some(40));
    assert_eq!(seen["faded"], 0, "{seen}");
    assert_eq!(seen["fades"], 0, "{seen}");
}

fn another_project_and_back() {
    set_timeout(45_000);
    let page = open_task(&one(), &[&a_designer("thinking", true), OTHER_PROJECT]);
    click(&page, TOGGLE);
    page.get_by_test_id(CARD).first().click();
    expect_attribute(&page, EDGE, "data-working", "true");
    open_project(&page, OTHER);
    expect_gone(&page, EDGE);
    watch_sign(&page);
    open_project(&page, PROJECT);
    expect_attribute(&page, EDGE, "data-working", "true");
    expect_sign_at_once(&page);

    // With an open Browser pane the window stays, out of sight. Nothing of the sign is drawn there.
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.getState().setBrowserOpen(task, true); }",
        TASK,
    );
    let hide_and_show = |shown: &[&str]| {
        open_project(&page, OTHER);
        expect(&page.get_by_test_id(VIEW)).to_be_attached();
        expect_gone(&page, EDGE);
        expect_gone(&page, DOTS);
        watch_sign(&page);
        open_project(&page, PROJECT);
        for id in shown {
            expect_attribute(&page, id, "data-working", "true");
        }
        expect_sign_at_once(&page);
    };
    hide_and_show(&[EDGE]);
    click(&page, BACK);
    expect_attribute(&page, DOTS, "data-working", "true");
    hide_and_show(&[EDGE, DOTS]);
}
