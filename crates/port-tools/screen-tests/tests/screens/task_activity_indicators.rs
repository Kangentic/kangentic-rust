//! What a user sees of an agent on the card of its task and in the open task: whether it works or waits, what it runs on, how full its
//! context is, and how much of the account's limits is used.
//!
//! An agent that has just started has said nothing. Its card then says so at its foot, and nothing in the title claims that it works.
use serde_json::{Value, json};

use crate::app::{fill, page_now, wait_for_sessions};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::one_agent::{OneAgent, SESSION, TASK, context_bar};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Task Activity Indicators > running idle without usage > running idle without usage shows mail icon and usage bar",
        idle_without_usage,
    ),
    (
        "Task Activity Indicators > running idle without usage > running idle with events but no usage shows mail icon and usage bar",
        idle_with_events,
    ),
    (
        "Task Activity Indicators > running idle without usage > running thinking without usage shows spinner icon and usage bar",
        thinking_without_usage,
    ),
    (
        "Task Activity Indicators > running idle with usage > task with usage data and idle activity shows mail icon and model name, and its dialog opens in view mode with the cost before the tokens and the bar at 25%",
        idle_with_usage,
    ),
    (
        "Task Activity Indicators > running idle with usage > usage dashboard layers live session COST, and reads tokens from the turn ledger",
        usage_dashboard,
    ),
    (
        "Task Activity Indicators > running idle with usage > Edit button in kebab menu is enabled while agent is thinking",
        edit_while_thinking,
    ),
    (
        "Task Activity Indicators > exited idle without usage > exited session does not show initializing bar",
        exited,
    ),
    (
        "Task Activity Indicators > exited idle without usage > stale exited session with null session_id does not show initializing bar",
        exited_and_unlinked,
    ),
    (
        "Task Activity Indicators > suspended idle without usage > suspended task shows neither activity icon, and a \"Paused\" bottom bar with pause icon",
        suspended,
    ),
    (
        "Task Activity Indicators > suspended idle without usage > suspended task in backlog dialog hides Resume button",
        suspended_in_to_do,
    ),
    (
        "Task Activity Indicators > queued idle without usage > queued task shows \"Queued...\" bottom bar with a still clock",
        queued,
    ),
    (
        "Task Activity Indicators > auto-save on session appear > auto-saves and exits edit mode when session appears",
        save_when_agent_starts,
    ),
    (
        "Task Activity Indicators > ContextBar spinner pill > shows \"Starting agent...\" spinner pill when CLI has reported no signal yet",
        starting,
    ),
    (
        "Task Activity Indicators > ContextBar spinner pill > default session (no override) shows the loading spinner, never \"Loading agent...\" or an agent-name fallback",
        starting_with_default_model,
    ),
    (
        "Task Activity Indicators > ContextBar spinner pill > never flashes the raw model override id - shows the loading spinner until status.json reports",
        starting_with_chosen_model,
    ),
    (
        "Task Activity Indicators > ContextBar spinner pill > shows model name with 0% bar when usage exists but no tokens streamed yet",
        no_tokens_yet,
    ),
    (
        "Task Activity Indicators > ContextBar spinner pill > shows \"Resuming agent...\" when session.resuming is true",
        resuming,
    ),
    (
        "Task Activity Indicators > ContextBar spinner pill > shows static \"Telemetry: TUI only\" pill (no spinner) for droid agent, in the board card footer and in the context bar",
        no_telemetry,
    ),
    (
        "Task Activity Indicators > running session with missing activity cache entry > title row shows idle mail icon (not spinner) when activity cache is empty, and the idle card carries no pulse",
        unknown_activity,
    ),
    (
        "Task Activity Indicators > rate limits pill > renders 5h and 7d bars in task detail ContextBar when usage.rateLimits is present, with a Clock icon for 5h and a Calendar icon for 7d",
        both_limits,
    ),
    (
        "Task Activity Indicators > rate limits pill > does not render pill when usage.rateLimits is absent",
        no_limits,
    ),
    (
        "Task Activity Indicators > rate limits pill > hides the pill for an agent that does not report rate limits, even with latestRateLimits populated globally",
        limits_of_other_agent,
    ),
    (
        "Task Activity Indicators > rate limits pill > shows the pill from the global snapshot for a reporting agent whose own usage has no rateLimits yet",
        limits_of_same_account,
    ),
    (
        "Task Activity Indicators > rate limits pill > tooltip omits \"via\" suffix when sourceSessionId points at a missing task row",
        tip_without_source,
    ),
    (
        "Task Activity Indicators > rate limits pill > does not render pill when usage.rateLimits is an empty array",
        empty_limits,
    ),
    (
        "Task Activity Indicators > rate limits pill > does not render pill when latestRateLimits.rateLimits is an empty array",
        empty_limits_of_account,
    ),
    (
        "Task Activity Indicators > rate limits pill > hides the pill once every window's resetsAt has passed",
        limits_that_ended,
    ),
    (
        "Task Activity Indicators > permission activity state > permission state shows the wait mark (not spinner) on task card, and the card carries no pulse",
        permission,
    ),
    (
        "Task Activity Indicators > permission activity state > permission -> thinking transition shows spinner without idle/mail flash",
        permission_to_thinking,
    ),
    (
        "Task Activity Indicators > task-detail header activity indicator > idle session shows a static amber ring with a centered pause on the header button",
        idle_ring,
    ),
    (
        "Task Activity Indicators > task-detail header activity indicator > permission -> thinking swaps the static idle ring for the spinning ring",
        ring_starts_to_spin,
    ),
    (
        "Task Activity Indicators > task-detail header activity indicator > preparing (launching) shows a muted launch overlay and a pause-less header spinner",
        preparing,
    ),
]);

const TITLE: &str = "Test Initializing Task";
const STARTING: &str = "Starting agent...";
const RESUMING: &str = "Resuming agent...";
/// In how many seconds the limit for five hours ends, and the one for a week.
const LATER: [i64; 2] = [3_600, 5 * 86_400];

/// The one task of the board, and what the core has of its agent.
struct Setup {
    status: &'static str,
    /// `None` when the core has no answer for the session.
    activity: Option<&'static str>,
    agent: Option<&'static str>,
    model: Option<&'static str>,
    usage: Option<Value>,
    lane: Option<&'static str>,
    has_events: bool,
    is_resuming: bool,
    /// The task does not name its session, as after a pause.
    is_unlinked: bool,
}

impl Setup {
    fn with(status: &'static str, activity: Option<&'static str>) -> Self {
        Self {
            status,
            activity,
            agent: None,
            model: None,
            usage: None,
            lane: None,
            has_events: false,
            is_resuming: false,
            is_unlinked: false,
        }
    }

    fn running(activity: &'static str) -> Self {
        Self::with("running", Some(activity))
    }

    /// The agent runs, waits and has reported this.
    fn reporting(usage: Value) -> Self {
        Self {
            usage: Some(usage),
            ..Self::running("idle")
        }
    }

    #[track_caller]
    fn launch(self) -> Page {
        let seed = json!({
            "session": SESSION, "activity": self.activity, "hasEvents": self.has_events, "usage": self.usage,
        });
        let linked = (!self.is_unlinked).then_some(SESSION);
        OneAgent {
            task: json!({
                "title": TITLE, "agent": self.agent, "model_override": self.model, "effort_override": null, "session_id": linked,
            }),
            session: json!({ "id": SESSION, "status": self.status, "resuming": self.is_resuming }),
            lane: self.lane,
            after: fill(
                include_str!("seeds/task_activity_indicators.js"),
                &[("SEED", &seed.to_string())],
            ),
            ..OneAgent::default()
        }
        .launch()
    }
}

/// What an agent reports that has used a quarter of its context.
fn usage() -> Value {
    json!({
        "model": { "id": "claude-sonnet", "displayName": "Claude Sonnet" },
        "contextWindow": {
            "usedPercentage": 25, "usedTokens": 1_500, "cacheTokens": 0, "totalInputTokens": 1_000, "totalOutputTokens": 500,
            "contextWindowSize": 200_000,
        },
        "cost": { "totalCostUsd": 0.01, "totalDurationMs": 5_000 },
    })
}

fn usage_with(limits: &Value) -> Value {
    let mut usage = usage();
    usage["rateLimits"] = limits.clone();
    usage
}

/// The limits for five hours and for a week: how much of each is used in percent, and in how many seconds it ends.
fn limits(used: [u32; 2], ends_in: [i64; 2]) -> Value {
    let now = page_now() / 1_000;
    json!([
        { "id": "five-hour", "label": "5h session", "iconKind": "session", "usedPercentage": used[0], "resetsAt": now + ends_in[0] },
        { "id": "seven-day", "label": "7d weekly", "iconKind": "period", "usedPercentage": used[1], "resetsAt": now + ends_in[1] },
    ])
}

/// Puts the limits of the account into the store, as if the agent of another session had just reported them.
#[track_caller]
fn know_limits(page: &Page, limits: &Value, source: &str) {
    // Their answer would put in what the agent of this page has reported.
    wait_for_sessions(page);
    page.evaluate_with(
        "([limits, sourceSessionId]) => {
          const seconds = { 'five-hour': 5 * 3600, 'seven-day': 7 * 86400 };
          const rateLimits = limits.map((limit) => ({ ...limit, windowDurationSeconds: seconds[limit.id] }));
          window.__zustandStores.session.setState({ latestRateLimits: { rateLimits, capturedAt: Date.now(), sourceSessionId } });
        }",
        json!([limits, source]),
    );
}

fn title(page: &Page) -> Locator {
    page.locator(&format!("text={TITLE}")).first()
}

/// A sign such as `agent-working` in the row of the title.
fn mark(page: &Page, name: &str) -> Locator {
    title(page)
        .locator("..")
        .locator(&format!(r#"[data-mark="{name}"]"#))
}

fn card(page: &Page) -> Locator {
    page.locator(&format!(r#"[data-task-id="{TASK}"]"#))
}

/// The foot of the card while the agent runs.
fn footer(page: &Page) -> Locator {
    card(page).get_by_test_id("usage-bar")
}

/// The foot of the card while it does not.
fn status(page: &Page) -> Locator {
    card(page).get_by_test_id("status-bar")
}

fn spinner(bar: &Locator) -> Locator {
    bar.locator(".lucide-loader-circle")
}

/// The first bar of the page, on the card or below the terminals.
#[track_caller]
fn expect_some_bar(page: &Page) -> Locator {
    let bar = page.get_by_test_id("usage-bar").first();
    expect(&bar).timeout(10_000).to_be_visible();
    bar
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

fn title_field(page: &Page) -> Locator {
    page.locator(r#".fixed input[placeholder="Task title"]"#)
}

#[track_caller]
fn open_task(page: &Page) -> Locator {
    title(page).click();
    let dialog = dialog(page);
    dialog.wait_visible(15_000);
    dialog
}

/// By its button, because a terminal can take Escape.
#[track_caller]
fn close_task(page: &Page) {
    page.get_by_test_id("task-detail-close").click();
    dialog(page).wait_hidden(3_000);
}

/// Opens the task and waits for the bar below its terminal.
#[track_caller]
fn open_context_bar(page: &Page) -> Locator {
    open_task(page);
    let bar = context_bar(page);
    expect(&bar).timeout(10_000).to_be_visible();
    bar
}

/// The bar of an open task says nothing of limits.
#[track_caller]
fn expect_no_limits(page: &Page) {
    let bar = open_context_bar(page);
    expect(&bar.get_by_test_id("rate-limits-pill")).to_have_count(0);
    close_task(page);
}

#[track_caller]
fn start_thinking(page: &Page) {
    // Their answer would put back what the agent did before.
    wait_for_sessions(page);
    page.evaluate_with(
        "(session) => { window.__zustandStores.session.getState().updateActivity(session, 'thinking'); }",
        SESSION,
    );
}

/// A card once had a ring that beat while its agent waited, which was a large halo on a wide card.
#[track_caller]
fn expect_no_pulse(page: &Page) {
    expect(&card(page)).to_be_visible();
    let classes = present(
        card(page)
            .get_attribute("class")
            .filter(|text| !text.is_empty()),
        "class on the card",
    );
    assert!(!classes.contains("animate-pulse-subtle"), "{classes}");
}

#[track_caller]
fn expect_waiting(page: &Page) {
    expect_some_bar(page);
    expect(&mark(page, "agent-working"))
        .not()
        .timeout(10_000)
        .to_be_visible();
    expect(&mark(page, "agent-idle"))
        .timeout(10_000)
        .to_be_visible();
}

fn idle_without_usage() {
    expect_waiting(&Setup::running("idle").launch());
}

fn idle_with_events() {
    let setup = Setup {
        has_events: true,
        ..Setup::running("idle")
    };
    expect_waiting(&setup.launch());
}

fn thinking_without_usage() {
    let page = Setup {
        has_events: true,
        ..Setup::running("thinking")
    }
    .launch();
    expect_some_bar(&page);
    expect(&mark(&page, "agent-working")).to_be_visible();
    expect(&mark(&page, "agent-idle")).not().to_be_visible();
}

fn idle_with_usage() {
    let page = Setup::reporting(usage()).launch();
    expect(&title(&page)).to_be_visible();
    expect(&mark(&page, "agent-idle")).to_be_visible();
    expect(&mark(&page, "agent-working")).not().to_be_visible();
    expect(&footer(&page)).to_be_visible();
    expect(&status(&page)).not().to_be_visible();
    expect(&footer(&page)).timeout(10_000).to_be_visible();
    expect(&footer(&page)).to_contain_text("Claude Sonnet");
    expect(&footer(&page)).not().to_contain_text(STARTING);
    expect(&footer(&page)).not().to_contain_text(RESUMING);

    open_task(&page);
    let bar = context_bar(&page);
    expect(&bar).to_be_visible();
    let texts = bar.locator("> *").all_text_contents();
    let place_of = |part: &str| texts.iter().position(|text| text.contains(part));
    let (cost, tokens) = (place_of("$"), place_of("1k"));
    assert!(cost.is_some(), "{texts:?}");
    assert!(tokens > cost, "{texts:?}");

    expect(&bar).to_be_visible();
    // A limit of the account has such a bar too, which is a `span`.
    let fill = bar.locator("div.h-full.rounded-full");
    expect(&fill).to_have_count(1);
    expect(&fill).to_have_attribute("data-percent", "25");
    let transform = fill.evaluate("(element) => element.style.transform");
    assert_eq!(transform, "scaleX(0.25)");

    expect(&page.locator(&format!(r#".fixed h2:has-text("{TITLE}")"#))).to_be_visible();
    expect(&title_field(&page)).not().to_be_visible();
    close_task(&page);
}

/// The cost of a running agent counts at once. Its tokens do not, because it reports how full its context is, and not what it used.
fn usage_dashboard() {
    // The dashboard is loaded when it is first opened.
    set_timeout(60_000);
    let page = Setup::reporting(usage()).launch();
    page.get_by_test_id("usage-stats-button").click();
    page.get_by_test_id("stats-page").wait_visible(10_000);
    page.get_by_test_id("kpi-tiles").wait_visible(40_000);
    expect(&page.get_by_test_id("kpi-cost-value"))
        .timeout(10_000)
        .to_contain_text("$0.01");
    let tokens = page.get_by_test_id("kpi-tokens");
    expect(&tokens).to_contain_text("80k");
    expect(&tokens).to_contain_text("60k in / 20k out");
    page.get_by_test_id("app-rail-projects").click();
    page.get_by_test_id("stats-page").wait_hidden(5_000);
}

fn edit_while_thinking() {
    let page = Setup {
        usage: Some(usage()),
        ..Setup::running("thinking")
    }
    .launch();
    open_task(&page);
    page.locator(r#"[aria-label="Actions"]"#).click();
    let edit = page
        .locator(r#"button:has-text("Edit")"#)
        .having(&page.locator(".lucide-pencil"));
    expect(&edit).to_be_visible();
    expect(&edit).to_be_enabled();
    edit.click();
    expect(&title_field(&page)).to_be_visible();
}

fn exited() {
    let page = Setup::with("exited", Some("idle")).launch();
    expect(&title(&page)).to_be_visible();
    expect(&mark(&page, "agent-working")).not().to_be_visible();
    expect(&page.get_by_test_id("status-bar"))
        .not()
        .to_be_visible();
}

fn exited_and_unlinked() {
    let page = Setup {
        is_unlinked: true,
        ..Setup::with("exited", Some("idle"))
    }
    .launch();
    expect(&title(&page)).to_be_visible();
    expect(&mark(&page, "agent-working")).not().to_be_visible();
    expect(&mark(&page, "agent-idle")).not().to_be_visible();
    expect(&page.get_by_test_id("status-bar"))
        .not()
        .to_be_visible();
}

#[track_caller]
fn open_suspended() -> Page {
    Setup {
        is_unlinked: true,
        ..Setup::with("suspended", Some("idle"))
    }
    .launch()
}

fn suspended() {
    let page = open_suspended();
    expect(&title(&page)).to_be_visible();
    expect(&mark(&page, "agent-idle")).not().to_be_visible();
    expect(&mark(&page, "agent-working")).not().to_be_visible();

    expect(&card(&page)).to_be_visible();
    let bar = status(&page);
    expect(&bar).to_be_visible();
    expect(&bar).to_contain_text("Paused");
    expect(&bar.locator(r#"[data-mark="agent-paused"]"#)).to_be_visible();
    expect(&spinner(&bar)).not().to_be_visible();
}

fn suspended_in_to_do() {
    let page = open_suspended();
    title(&page).click();
    expect(&dialog(&page)).to_be_visible();
    expect(&page.locator("text=Resume session"))
        .not()
        .to_be_visible();
    // Whatever has the focus, this shortcut arrives.
    page.press("Control+Shift+W");
    dialog(&page).wait_hidden(8_000);
}

fn queued() {
    let page = Setup::with("queued", Some("idle")).launch();
    expect(&card(&page)).to_be_visible();
    let bar = status(&page);
    expect(&bar).to_be_visible();
    expect(&bar).to_contain_text("Queued...");
    expect(&bar.locator(".lucide-clock")).to_be_visible();
    expect(&bar.locator(".animate-spin")).to_have_count(0);
    expect(&mark(&page, "agent-idle")).not().to_be_visible();
}

/// A task without an agent opens with its fields. When an agent starts meanwhile, what was typed is saved.
fn save_when_agent_starts() {
    let page = OneAgent {
        task: json!({ "title": TITLE, "agent": null }),
        without_session: true,
        ..OneAgent::default()
    }
    .launch();
    title(&page).click();
    let field = title_field(&page);
    field.wait_visible(15_000);
    expect(&field).to_be_visible();
    field.fill("Updated Title");
    page.evaluate_with(
        "async (task) => { await window.__zustandStores.session.getState().resumeSession(task); }",
        TASK,
    );
    expect(&page.locator(r#".fixed h2:has-text("Updated Title")"#))
        .timeout(3_000)
        .to_be_visible();
    expect(&field).not().to_be_visible();
}

fn starting() {
    let page = Setup::with("running", None).launch();
    let bar = expect_some_bar(&page);
    expect(&bar).to_contain_text(STARTING);
    expect(&spinner(&bar)).to_be_visible();
}

/// The agent chooses the model, so nobody knows it before the agent reports. The card says neither a guess nor the agent's name.
fn starting_with_default_model() {
    let page = Setup {
        agent: Some("claude"),
        has_events: true,
        ..Setup::running("idle")
    }
    .launch();
    let bar = footer(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    expect(&bar).to_contain_text(STARTING);
    expect(&spinner(&bar)).to_be_visible();
    expect(&bar).not().to_contain_text("Loading agent...");
    expect(&bar).not().to_contain_text("Claude Code");
}

fn starting_with_chosen_model() {
    let page = Setup {
        agent: Some("claude"),
        model: Some("claude-opus-4-8"),
        has_events: true,
        ..Setup::running("idle")
    }
    .launch();
    let bar = footer(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    expect(&bar).to_contain_text(STARTING);
    expect(&bar).not().to_contain_text("claude-opus-4-8");
    expect(&bar).not().to_contain_text("Loading agent...");
}

fn no_tokens_yet() {
    let mut nothing = usage();
    nothing["contextWindow"] = json!({
        "usedPercentage": 0, "usedTokens": 0, "cacheTokens": 0, "totalInputTokens": 0, "totalOutputTokens": 0,
        "contextWindowSize": 200_000,
    });
    nothing["cost"] = json!({ "totalCostUsd": 0, "totalDurationMs": 0 });
    let page = Setup::reporting(nothing).launch();
    let bar = footer(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    expect(&bar).to_contain_text("Claude Sonnet");
    expect(&bar).to_contain_text("0%");
    expect(&bar).not().to_contain_text("Loading agent...");
    let fill = bar.locator("div.h-full.rounded-full");
    expect(&fill).to_have_count(1);
    expect(&fill).to_have_attribute("data-percent", "0");
}

fn resuming() {
    let page = Setup {
        is_resuming: true,
        ..Setup::with("running", None)
    }
    .launch();
    let bar = expect_some_bar(&page);
    expect(&bar).to_contain_text(RESUMING);
    expect(&spinner(&bar)).to_be_visible();
}

/// This agent never reports anything, so a spinner that waits for it would spin for ever.
fn no_telemetry() {
    let page = Setup {
        agent: Some("droid"),
        ..Setup::with("running", None)
    }
    .launch();
    let on_card = footer(&page);
    expect(&on_card).to_contain_text("Telemetry: TUI only");
    expect(&on_card).not().to_contain_text(STARTING);
    expect(&spinner(&on_card)).to_have_count(0);

    let bar = open_context_bar(&page);
    expect(&bar).to_have_attribute("data-live-telemetry", "unsupported");
    expect(&bar).to_contain_text("Telemetry: TUI only");
    expect(&spinner(&bar)).to_have_count(0);
    expect(&bar).not().to_contain_text(STARTING);
    expect(&bar).not().to_contain_text(RESUMING);
    let pill = bar.locator("span[aria-description]").first();
    let tip = present(pill.get_attribute("aria-description"), "tip on the pill");
    assert!(tip.contains("/cost") || tip.contains("/context"), "{tip}");
}

/// The core can lose what an agent does. The card then says that it waits, because an agent that works says so soon.
fn unknown_activity() {
    let page = Setup {
        usage: Some(usage()),
        ..Setup::with("running", None)
    }
    .launch();
    expect_some_bar(&page);
    expect(&mark(&page, "agent-idle"))
        .timeout(10_000)
        .to_be_visible();
    expect(&mark(&page, "agent-working")).not().to_be_visible();
    expect_no_pulse(&page);
}

fn both_limits() {
    let page = Setup::reporting(usage_with(&limits([18, 4], LATER))).launch();
    let pill = open_context_bar(&page).get_by_test_id("rate-limits-pill");
    expect(&pill).to_be_visible();
    expect(&pill).to_contain_text("18%");
    expect(&pill).to_contain_text("4%");
    expect(&pill.locator("svg")).to_have_count(2);
    expect(&pill.locator(".lucide-clock")).to_have_count(1);
    expect(&pill.locator(".lucide-calendar")).to_have_count(1);
    close_task(&page);
}

fn no_limits() {
    expect_no_limits(&Setup::reporting(usage()).launch());
}

fn limits_of_other_agent() {
    let page = Setup {
        agent: Some("codex"),
        ..Setup::reporting(usage())
    }
    .launch();
    know_limits(&page, &limits([65, 30], LATER), "some-other-session");
    expect_no_limits(&page);
}

/// The limits are those of the account, so an agent that has just started shows what the others know.
fn limits_of_same_account() {
    let page = Setup::reporting(usage()).launch();
    know_limits(&page, &limits([65, 30], LATER), "some-other-session");
    let pill = open_context_bar(&page).get_by_test_id("rate-limits-pill");
    expect(&pill).to_be_visible();
    expect(&pill).to_contain_text("65%");
    expect(&pill).to_contain_text("30%");
    close_task(&page);
}

fn tip_without_source() {
    let page = Setup::reporting(usage_with(&limits([18, 4], LATER))).launch();
    let limits = limits([50, 20], LATER);
    know_limits(&page, &limits, "orphan-session-with-no-task");
    let pill = open_context_bar(&page).get_by_test_id("rate-limits-pill");
    expect(&pill).to_be_visible();
    let tip = present(
        pill.get_attribute("aria-description")
            .filter(|text| !text.is_empty()),
        "tip on the pill",
    );
    assert!(!tip.contains(" via "), "{tip}");
    close_task(&page);
}

fn empty_limits() {
    expect_no_limits(&Setup::reporting(usage_with(&json!([]))).launch());
}

fn empty_limits_of_account() {
    let page = Setup::reporting(usage_with(&limits([18, 4], LATER))).launch();
    know_limits(&page, &json!([]), SESSION);
    expect_no_limits(&page);
}

fn limits_that_ended() {
    let page = Setup::reporting(usage_with(&limits([18, 4], [-60, -60]))).launch();
    let bar = open_context_bar(&page);
    // The store has them, so it is their end that hides the pill.
    let are_known = || {
        page.evaluate("() => window.__zustandStores.session.getState().latestRateLimits !== null")
    };
    poll(are_known).to_be(true);
    expect(&bar.get_by_test_id("rate-limits-pill")).to_have_count(0);
    close_task(&page);
}

/// An agent that has a question, and has not said of which kind.
#[track_caller]
fn open_asking(lane: Option<&'static str>) -> Page {
    Setup {
        usage: Some(usage()),
        lane,
        ..Setup::running("permission")
    }
    .launch()
}

fn permission() {
    let page = open_asking(None);
    expect_some_bar(&page);
    expect(&mark(&page, "agent-question"))
        .timeout(10_000)
        .to_be_visible();
    expect(&mark(&page, "agent-idle")).to_have_count(0);
    expect(&mark(&page, "agent-working")).not().to_be_visible();
    expect_no_pulse(&page);
}

fn permission_to_thinking() {
    let page = open_asking(None);
    expect_some_bar(&page);
    expect(&mark(&page, "agent-question"))
        .timeout(10_000)
        .to_be_visible();
    start_thinking(&page);
    expect(&mark(&page, "agent-working")).to_be_visible();
    expect(&mark(&page, "agent-idle")).not().to_be_visible();
}

/// The button in the head of an open task. An open task hides the card, so the ring around the button says how the agent is doing.
/// To Do has no such button.
#[track_caller]
fn open_task_with_pause_button(page: &Page) -> Locator {
    title(page).wait_visible(15_000);
    open_task(page).locator(r#"button[aria-label="Pause session"]"#)
}

/// The ring that stands still, or the one that spins, and not the other.
#[track_caller]
fn expect_ring(button: &Locator, shown: &str, hidden: &str) {
    let ring = |name: &str| button.locator(&format!(r#"[data-mark="control-pause-{name}"]"#));
    expect(&ring(shown)).to_be_visible();
    expect(&ring(hidden)).to_have_count(0);
}

fn idle_ring() {
    let page = Setup {
        lane: Some("Executing"),
        ..Setup::reporting(usage())
    }
    .launch();
    let button = open_task_with_pause_button(&page);
    expect(&button).timeout(10_000).to_be_visible();
    expect_ring(&button, "idle", "working");
}

fn ring_starts_to_spin() {
    let page = open_asking(Some("Executing"));
    let button = open_task_with_pause_button(&page);
    expect(&button).timeout(10_000).to_be_visible();
    expect_ring(&button, "idle", "working");
    start_thinking(&page);
    expect_ring(&button, "working", "idle");
}

/// The work tree is made before there is an agent. A grey spinner stands for that, and no ring, which would speak of an agent.
fn preparing() {
    let page = OneAgent {
        task: json!({ "title": TITLE, "agent": null, "description": "Launching task." }),
        lane: Some("Executing"),
        without_session: true,
        ..OneAgent::default()
    }
    .launch();
    title(&page).wait_visible(15_000);
    // Their answer decides which tasks wait for an agent.
    wait_for_sessions(&page);
    page.evaluate_with(
        "(task) => { window.__zustandStores.session.setState({ spawnProgress: { [task]: 'Creating worktree...' } }); }",
        TASK,
    );
    let button = open_task_with_pause_button(&page);
    expect(&dialog(&page).get_by_text("Creating worktree...").first())
        .timeout(10_000)
        .to_be_visible();
    expect(&spinner(&button)).to_be_visible();
    expect(&button.locator(r#"[data-mark^="control-pause-"]"#)).to_have_count(0);
}
