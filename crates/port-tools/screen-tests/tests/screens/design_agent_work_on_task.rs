//! A task whose own agent is done and whose Design agent still draws is a task at work. Its card says so, and the notice that the
//! agent has finished comes only when both are done.
use serde_json::json;

use crate::app::settle_frames;
use crate::board::toast_count_right_now;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, PROJECT, SESSION, TASK};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "The Design agent at work on a task > the card shows it working, the own agent finishing raises no toast until the Design agent stops",
    shows_both_agents,
)]);

const TITLE: &str = "Draw the pricing page";
const DESIGN_SESSION: &str = "session-design";
/// The task that stands for the Design agent.
const DESIGN_TASK: &str = "task-design";
const DESIGN_AGENT: &str = "window.__mockPreConfigure((state) => {
  state.sessions.push({
    ...state.sessions[0], id: 'session-design', taskId: 'task-design', pid: 9401, transient: true, designAgentFor: 'task-one',
  });
});";

/// The core says what an agent does now. What follows from it, a notice too, is on the screen when this comes back.
#[track_caller]
fn say(page: &Page, session: &str, activity: &str) {
    let task = if session == SESSION {
        TASK
    } else {
        DESIGN_TASK
    };
    page.evaluate_with(
        "([session, activity, project, task]) => {
          window.__mockFireActivity(session, activity, { kind: activity, since: Date.now() }, project, task);
        }",
        [session, activity, PROJECT, task],
    );
    poll(|| {
        page.evaluate_with(
            "(id) => window.__zustandStores.session.getState().sessionActivity[id]",
            session,
        )
    })
    .to_be(activity);
    settle_frames(page, 2);
}

#[track_caller]
fn expect_no_notice(page: &Page) {
    assert_eq!(toast_count_right_now(page, ""), 0);
}

fn shows_both_agents() {
    set_timeout(45_000);
    let page = OneAgent {
        task: json!({ "title": TITLE }),
        lane: Some("Code Review"),
        after: DESIGN_AGENT.to_owned(),
        size: Some((1600, 1000)),
        ..OneAgent::default()
    }
    .launch();
    let card = page.locator(&format!("[data-task-id=\"{TASK}\"]"));
    card.wait_visible(10_000);
    poll(|| page.evaluate("() => window.__zustandStores.session.getState().sessions.length"))
        .to_be(2);
    // Notices go by themselves after some seconds, a wrong one too. So these stay for a minute.
    page.evaluate(
        "() => window.__zustandStores.config.setState(({ config }) => {
          const toasts = { ...config.notifications.toasts, durationSeconds: 60 };
          return { config: { ...config, notifications: { ...config.notifications, toasts } } };
        })",
    );
    let working = card.locator(r#"[data-mark="agent-working"]"#);
    let idle = card.locator(r#"[data-mark="agent-idle"]"#);

    say(&page, SESSION, "thinking");
    expect(&working).to_be_visible();

    say(&page, DESIGN_SESSION, "thinking");
    expect_no_notice(&page);

    // The own agent is done, and the Design agent is not.
    say(&page, SESSION, "idle");
    expect_no_notice(&page);
    expect(&working).to_be_visible();
    expect(&idle).to_have_count(0);
    say(&page, DESIGN_SESSION, "thinking");
    expect_no_notice(&page);

    // Now both are.
    say(&page, DESIGN_SESSION, "idle");
    let finished = || toast_count_right_now(&page, "Agent finished");
    poll(finished).to_be(1);
    expect(&page.get_by_test_id("toast").having_text("Agent finished")).to_contain_text(TITLE);
    expect(&idle).to_be_visible();
    expect(&working).to_have_count(0);
    // It is told once, whatever the Design agent does next.
    say(&page, DESIGN_SESSION, "thinking");
    assert_eq!(finished(), 1);
}
