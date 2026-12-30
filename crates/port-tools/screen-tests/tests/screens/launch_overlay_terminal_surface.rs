//! What covers a terminal until its agent has drawn something has the colors of the terminal, and not those of the theme.
//!
//! So the window shows one color from "Creating worktree..." to the agent's first output, also with the colors of the user. An agent that
//! has drawn nothing yet keeps its cover. The other cases have a task that still waits for its agent.
use serde_json::{Value, json};

use crate::board::wait_for_sessions;
use crate::expect::expect;
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, TASK};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "LaunchOverlay terminal colors > matches the resolved default terminal background, not the theme surface",
        usual_colors,
    ),
    (
        "LaunchOverlay terminal colors > tracks a custom terminal foreground override",
        own_foreground,
    ),
    (
        "LaunchOverlay terminal colors > tracks a custom terminal background override",
        own_background,
    ),
    (
        "LaunchOverlay terminal colors > the pre-session pane paints the default terminal colors",
        before_the_agent,
    ),
    (
        "LaunchOverlay terminal colors > the pre-session pane tracks a custom terminal background override",
        before_the_agent_with_own_background,
    ),
]);

/// What a terminal has when the user chose no colors.
const USUAL_BACKGROUND: &str = "rgb(12, 12, 12)";
const USUAL_FOREGROUND: &str = "rgb(228, 228, 231)";
const TITLE: &str = "Overlay Terminal Task";

/// A task in Code Review, with these colors of the user for terminals.
fn with_colors(colors: &Value) -> OneAgent {
    let after = format!(
        "window.__mockPreConfigure((state) => {{
          const terminal = state.config.terminal;
          state.config.terminal = {{ ...terminal, colors: {{ ...terminal?.colors, ...{colors} }} }};
        }});"
    );
    OneAgent {
        task: json!({ "title": TITLE }),
        lane: Some("Code Review"),
        after,
        ..OneAgent::default()
    }
}

#[track_caller]
fn launch(seed: &OneAgent) -> Page {
    let page = seed.launch();
    wait_for_sessions(&page);
    page
}

/// The task has no agent yet, and its work tree is being made.
#[track_caller]
fn launch_before_the_agent(colors: &Value) -> Page {
    let page = launch(&OneAgent {
        without_session: true,
        ..with_colors(colors)
    });
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.getState().setSpawnProgress(task, 'Creating worktree...'); }",
        TASK,
    );
    page
}

#[track_caller]
fn open_task(page: &Page) -> Locator {
    let lane = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    lane.wait_visible(15_000);
    lane.locator(&format!("text={TITLE}")).first().click();
    let window = page.locator(r#"[data-testid="task-detail-dialog"]"#);
    window.wait_visible(5_000);
    window
}

fn cover_of(window: &Locator) -> Locator {
    window.locator(r#"[data-testid="launch-overlay"]"#)
}

fn terminal_of(window: &Locator) -> Locator {
    window.locator(r#"[data-testid="terminal-tab-container"]"#)
}

#[track_caller]
fn style_of(element: &Locator, name: &str) -> Value {
    element.evaluate_with("(element, name) => getComputedStyle(element)[name]", name)
}

fn usual_colors() {
    let page = launch(&with_colors(&json!({})));
    let window = open_task(&page);
    let cover = cover_of(&window);
    expect(&cover).to_be_visible();
    let background = style_of(&cover, "backgroundColor");
    assert_eq!(background, USUAL_BACKGROUND);
    // The same as what is under it, so nothing changes when it goes.
    assert_eq!(
        background,
        style_of(&terminal_of(&window), "backgroundColor")
    );

    let label = cover.locator("span");
    assert_eq!(style_of(&label, "color"), USUAL_FOREGROUND);
    // A terminal has no color for quiet words, so these are a bit transparent.
    assert_eq!(style_of(&label, "opacity"), "0.7");
}

fn own_foreground() {
    let page = launch(&with_colors(&json!({ "foreground": "#00ff00" })));
    let cover = cover_of(&open_task(&page));
    expect(&cover).to_be_visible();
    assert_eq!(style_of(&cover.locator("span"), "color"), "rgb(0, 255, 0)");
}

fn own_background() {
    let page = launch(&with_colors(&json!({ "background": "#ff00ff" })));
    let cover = cover_of(&open_task(&page));
    expect(&cover).to_be_visible();
    assert_eq!(style_of(&cover, "backgroundColor"), "rgb(255, 0, 255)");
}

fn before_the_agent() {
    let page = launch_before_the_agent(&json!({}));
    let window = open_task(&page);
    let cover = cover_of(&window);
    expect(&cover).to_be_visible();
    expect(&cover).to_contain_text("Creating worktree...");
    // Without an agent there is no terminal under it.
    expect(&terminal_of(&window)).to_have_count(0);
    assert_eq!(style_of(&cover, "backgroundColor"), USUAL_BACKGROUND);
    assert_eq!(style_of(&cover.locator("span"), "color"), USUAL_FOREGROUND);
}

fn before_the_agent_with_own_background() {
    let page = launch_before_the_agent(&json!({ "background": "#ff00ff" }));
    let window = open_task(&page);
    let cover = cover_of(&window);
    expect(&cover).to_be_visible();
    expect(&terminal_of(&window)).to_have_count(0);
    assert_eq!(style_of(&cover, "backgroundColor"), "rgb(255, 0, 255)");
}
