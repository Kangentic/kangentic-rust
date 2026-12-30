//! The Usage tab: the runs of the task, its agents, and its calls in the background.
use serde_json::{Value, json};

use super::report::{
    ISOLATED, MAIN, background_call, call_totals, conversation, design_agent, executing, first_run,
    full_report, isolated_agent, main_agent, planning, review, run, run_totals, totals, with,
};
use super::{App, Completed, reported};
use crate::app::settle_frames;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::steps::set_timeout;

/// The tables of the tools that ran, as the core works them out.
const TOOL_QUESTIONS: [&str; 2] = ["sessions.getToolBreakdown", "sessions.getToolResultTokens"];

impl App {
    fn run_rows(&self) -> Locator {
        self.runs().get_by_test_id("completed-run-row")
    }

    /// The cells of the last row of Runs.
    fn runs_total(&self) -> Locator {
        self.runs()
            .get_by_test_id("completed-runs-total")
            .locator("td")
    }

    fn agents(&self) -> Locator {
        self.get_by_test_id("completed-agents")
    }

    fn calls(&self) -> Locator {
        self.get_by_test_id("completed-background-calls")
    }

    fn call_rows(&self) -> Locator {
        self.calls().get_by_test_id("completed-background-call-row")
    }

    fn calls_total(&self) -> Locator {
        self.get_by_test_id("completed-background-calls-total")
            .locator("td")
    }
}

/// The full report with other totals, by the names of the core.
fn with_totals(changes: Value) -> Value {
    with(full_report(), json!({ "totals": with(totals(), changes) }))
}

/// The report with only these conversations.
fn with_conversations(conversations: &[Value], runs: Value) -> Value {
    with(
        with_totals(json!({ "runs": runs })),
        json!({ "conversations": conversations }),
    )
}

/// The button of a run that has the id of its conversation.
fn pills(rows: &Locator) -> Locator {
    rows.get_by_test_id("completed-copy-conversation-id")
}

pub fn calls_without_figures() {
    // A call from before the app kept the figures of one.
    let unrecorded = |name: &str| {
        background_call(json!({
            "column": executing(),
            "automationName": name,
            "automationType": "move_to_column",
            "outcome": "ran",
            "model": null,
            "effort": null,
        }))
    };
    let report = with(
        with_totals(json!({ "backgroundCalls": call_totals(None, None, None) })),
        json!({
            "backgroundCalls": [unrecorded("Apply findings"), unrecorded("On to Code Review")],
        }),
    );
    let app = reported(report).open_usage();
    expect(&app.calls_total()).to_have_texts(&["Total", "-", "-", "-"]);
}

pub fn no_column_history() {
    let app = Completed::default().open();
    expect(&app.get_by_test_id("completed-route")).to_have_count(0);
    app.open_usage();
    let head = app.runs().locator("thead");
    expect(&head).not().to_contain_text("Column");
    expect(&head).not().to_contain_text("Compactions");
    expect(&app.run_rows()).to_have_count(1);
    expect(&head.locator("th").first()).to_have_text("Session");
    expect(&pills(&app.runs())).to_have_text("abc12345");
    let total = app.runs().get_by_test_id("completed-runs-total");
    expect(&total).to_contain_text("17s");
    expect(&total).to_contain_text("$0.08");

    // Nobody noted what each agent used, so the figures of the session stand there: one row, and no total.
    let agents = app.agents();
    let row = agents.get_by_test_id("completed-agent-row");
    expect(&agents).to_contain_text("From session totals");
    expect(&agents.locator("thead")).to_contain_text("Input with cache");
    expect(&row).to_have_count(1);
    expect(&row).to_contain_text("12.5k");
    expect(&agents.get_by_test_id("completed-agents-total")).to_have_count(0);
    // Only one agent cost something, so there is nothing to split.
    expect(&app.metric("cost")).to_have_accessible_description("");
}

pub fn runs() {
    let app = reported(full_report()).open_usage();
    let head = app.runs().locator("thead");
    expect(&head.locator("th")).to_contain_texts(&["Column", "Session", "Started"]);
    expect(&head).to_contain_text("Compactions");
    let rows = app.run_rows();
    expect(&rows).to_have_count(3);
    let pills = pills(&rows);
    expect(&pills).to_have_texts(&["0407afe2", "0407afe2", "096842a0"]);

    // Code Review has a conversation of its own, and its button says so with an icon and in its tip.
    let icon_of = |place: usize| pills.nth(place).get_by_test_id("isolated-icon");
    expect(&icon_of(2)).to_have_count(1);
    expect(&icon_of(0)).to_have_count(0);
    expect(&icon_of(1)).to_have_count(0);
    expect(&pills.nth(2))
        .to_have_accessible_description(pattern("^Copy isolated conversation ID", ""));
    expect(&pills.nth(0)).to_have_accessible_description(pattern("^Copy conversation ID", ""));

    expect(&rows.nth(1).get_by_test_id("report-column-label"))
        .to_have_texts(&["Planning", "Executing"]);
    expect(&rows.nth(0)).to_contain_text("Plan");
    expect(&rows.nth(2)).to_contain_text("Auto");
    expect(&app.runs().get_by_test_id("completed-runs-total")).to_contain_text("$42.78");

    // It shows the start of the id and copies the whole one.
    app.page.evaluate(
        "() => {
          window.__copied = [];
          navigator.clipboard.writeText = async (text) => { window.__copied.push(text); };
        }",
    );
    pills.nth(2).click();
    poll(|| app.page.evaluate("() => window.__copied")).to_be(json!([ISOLATED]));
}

pub fn sorts() {
    let app = reported(full_report()).open_usage();
    let runs = app.runs();
    let costs = app.run_rows().locator("td:nth-last-child(2)");
    let sort = app.get_by_test_id("completed-runs-sort-cost");
    let header = runs.locator("th").having(&sort);
    expect(&costs).to_have_texts(&["$1.85", "$24.19", "$16.74"]);

    sort.click();
    expect(&costs).to_have_texts(&["$24.19", "$16.74", "$1.85"]);
    expect(&header).to_have_attribute("aria-sort", "descending");
    sort.click();
    expect(&costs).to_have_texts(&["$1.85", "$16.74", "$24.19"]);
    expect(&header).to_have_attribute("aria-sort", "ascending");
    sort.click();
    expect(&costs).to_have_texts(&["$1.85", "$24.19", "$16.74"]);
    expect(&header)
        .not()
        .to_have_attribute("aria-sort", pattern(".+", ""));
    // The total stays below all of them.
    expect(&runs.locator("tbody tr").last())
        .to_have_attribute("data-testid", "completed-runs-total");

    let agents = app.agents();
    let first = agents.get_by_test_id("completed-agent-row").first();
    let sort = app.get_by_test_id("completed-agents-sort-cost");
    sort.click();
    expect(&first).to_have_attribute("data-agent-kind", "main");
    sort.click();
    expect(&first).to_have_attribute("data-agent-kind", "design");
    expect(&agents.locator("tbody tr").last())
        .to_have_attribute("data-testid", "completed-agents-total");
}

pub fn returns_to_a_column() {
    let there_and_back = with(
        first_run(),
        json!({ "columns": [planning(), executing(), planning()] }),
    );
    let app = reported(with_conversations(
        &[conversation(MAIN, &[there_and_back])],
        run_totals(1, Some(722_000), Some(1.85), 23, 0),
    ))
    .open_usage();
    let columns = app.run_rows().nth(0).get_by_test_id("report-column-label");
    expect(&columns).to_have_count(3);
    expect(&columns).to_have_texts(&["Planning", "Executing", "Planning"]);
}

pub fn total_of_nothing() {
    let runs = [
        run("leg-1", "03:04", None, None, 23, &[planning()]),
        run("leg-2", "03:18", None, None, 241, &[planning()]),
    ];
    let app = reported(with_conversations(
        &[conversation(MAIN, &runs)],
        run_totals(2, None, None, 264, 0),
    ))
    .open_usage();
    expect(&app.run_rows()).to_have_count(2);
    // Without a compaction the cells are the name, Runtime, Cost and Tool calls.
    expect(&app.runs().locator("thead"))
        .not()
        .to_contain_text("Compactions");
    let total = app.runs_total();
    expect(&total).to_have_count(4);
    expect(&total.nth(1)).to_have_text("-");
    expect(&total.nth(2)).to_have_text("-");
}

pub fn total_of_one() {
    let runs = [
        first_run(),
        run("leg-2", "03:18", None, None, 241, &[planning()]),
    ];
    let app = reported(with_conversations(
        &[conversation(MAIN, &runs)],
        run_totals(2, Some(722_000), Some(1.85), 264, 0),
    ))
    .open_usage();
    let total = app.runs_total();
    expect(&total).to_have_count(4);
    expect(&total.nth(1)).to_have_text("12m 2s");
    expect(&total.nth(2)).to_have_text("$1.85");
}

pub fn crashed_run() {
    let mut report = full_report();
    report["conversations"][0]["runs"][0]["exitCode"] = json!(1_073_807_364);
    let app = reported(report).open();
    app.expect_status("Completed");
    app.open_usage();
    let marks = app.get_by_test_id("completed-run-exited");
    expect(&marks).to_have_count(1);
    expect(&marks).to_have_attribute("aria-label", "Exited (1073807364)");
    let in_the_first = app.run_rows().nth(0).get_by_test_id("completed-run-exited");
    expect(&in_the_first).to_have_count(1);
}

pub fn tools_of_a_run() {
    set_timeout(45_000);
    let app = reported(full_report()).launch();
    app.record(&TOOL_QUESTIONS);
    app.open_task();
    app.open_usage();
    app.forget_asked();
    let rows = app.run_rows();
    let table = app.get_by_test_id("completed-tool-breakdown-popover");
    let names = table.locator("tbody tr td:first-child");

    // Nothing is on record of the tools of the first run, so its count is only a text.
    expect(&rows.nth(0).get_by_test_id("completed-run-tool-calls")).to_have_count(0);
    let pill = rows.nth(1).get_by_test_id("completed-run-tool-calls");
    pill.click();

    expect(&table).to_be_visible();
    expect(&names).to_have_texts(&["Edit", "Grep"]);
    assert!(table.bounding_box().y >= pill.bounding_box().bottom() - 1.0);

    expect(&names).to_have_texts(&["Edit", "Grep"]);
    // After two frames whoever wanted to ask has asked.
    settle_frames(&app.page, 2);
    for question in TOOL_QUESTIONS {
        app.expect_never_asked(question);
    }

    app.page.press("Escape");
    expect(&table).to_have_count(0);
    expect(&app.get_by_test_id("completed-task-view")).to_be_visible();

    // Closing it is one more chance to ask.
    settle_frames(&app.page, 2);
    for question in TOOL_QUESTIONS {
        app.expect_never_asked(question);
    }
}

pub fn agents_and_calls() {
    set_timeout(45_000);
    let app = reported(full_report()).open_usage();
    let agents = app.agents();
    let rows = agents.get_by_test_id("completed-agent-row");
    expect(&rows).to_have_count(3);
    for (place, kind) in ["main", "isolated", "design"].into_iter().enumerate() {
        expect(&rows.nth(place)).to_have_attribute("data-agent-kind", kind);
    }
    expect(&agents.locator("thead th")).to_have_texts(&[
        "Agent",
        "Model",
        "Effort",
        "Input",
        "Output",
        "Cache read",
        "Tool calls",
        "Cost",
    ]);
    expect(&rows.nth(0)).to_contain_text("76.6M");
    expect(&rows.nth(2).locator("td"))
        .to_have_texts(&["Design", "Opus 5.5", "high", "-", "-", "-", "12", "$4.80"]);
    expect(&agents.get_by_test_id("completed-agents-total")).to_contain_text("$47.58");
    expect(&agents).not().to_contain_text("From session totals");

    let cost = app.metric("cost");
    expect(&cost).to_contain_text("$47.58");
    expect(&cost).to_have_accessible_description(pattern(
        r"^Main \$26\.04\s+Isolated \$16\.74\s+Design \$4\.80$",
        "",
    ));

    let calls = app.calls();
    expect(&calls.locator("thead")).to_contain_text("Outcome");
    let rows = app.call_rows();
    expect(&rows).to_have_count(4);
    expect(&rows.nth(0)).to_contain_text("Generate title");
    // No automation asked for the title, so there is no outcome.
    expect(&rows.nth(0).get_by_test_id("completed-call-outcome")).to_have_count(0);
    expect(&rows.nth(1)).to_contain_text("Apply findings");
    expect(&rows.nth(1).get_by_test_id("completed-call-label"))
        .to_have_accessible_description("Condition: The final message lists findings.");
    let outcomes = calls.get_by_test_id("completed-call-outcome");
    expect(&outcomes).to_have_count(3);
    let wanted = [
        ("Ran", "ran", "Ran: The reply lists two findings."),
        (
            "Skipped",
            "skipped",
            "Skipped: The reply still lists findings to apply.",
        ),
        (
            "Error",
            "error",
            "Error: The Automation agent could not check the condition: timed out",
        ),
    ];
    for (place, (text, outcome, tip)) in wanted.into_iter().enumerate() {
        let pill = outcomes.nth(place);
        expect(&pill).to_have_text(text);
        expect(&pill).to_have_attribute("data-outcome", outcome);
        expect(&pill).to_have_accessible_description(tip);
    }
    // 2.1k, 14.8k and 9k. The check that answered two automations counts once.
    expect(&calls.get_by_test_id("completed-background-calls-total")).to_contain_text("25.9k");
    expect(&calls.get_by_test_id("completed-background-calls-toggle")).to_have_count(0);
}

pub fn one_agent_spent() {
    let agents = [main_agent(), isolated_agent(None), design_agent(0.0)];
    let app = reported(with(full_report(), json!({ "agents": agents }))).open();
    expect(&app.metric("cost")).to_contain_text("$47.58");
    expect(&app.metric("cost")).to_have_accessible_description("");
}

pub fn two_agents_spent() {
    let agents = [main_agent(), isolated_agent(Some(16.74))];
    let app = reported(with(full_report(), json!({ "agents": agents }))).open();
    expect(&app.metric("cost")).to_contain_text("$47.58");
    expect(&app.metric("cost"))
        .to_have_accessible_description(pattern(r"^Main \$26\.04\s+Isolated \$16\.74$", ""));
}

pub fn totals_of_the_report() {
    // None of these is the sum of the rows, so a table that adds up its own rows shows something else.
    let app = reported(with_totals(json!({
        "runs": run_totals(3, Some(3_600_000), Some(99.5), 538, 1),
        "agents": {
            "inputTokens": 1_187_524,
            "outputTokens": 266_900,
            "cacheReadTokens": 78_240_000,
            "toolCallCount": 999,
            "costUsd": 99.5,
        },
        "backgroundCalls": call_totals(Some(61_000), Some(0.5), Some(77_000)),
    })))
    .open_usage();
    // The name, Compactions, Runtime, Cost and Tool calls.
    expect(&app.runs_total().nth(2)).to_have_text("1h");
    expect(&app.runs_total().nth(3)).to_have_text("$99.50");
    // The name, three kinds of tokens, Tool calls and Cost.
    let agents = app
        .agents()
        .get_by_test_id("completed-agents-total")
        .locator("td");
    expect(&agents.nth(4)).to_have_text("999");
    expect(&agents.nth(5)).to_have_text("$99.50");
    expect(&app.calls_total()).to_have_texts(&["Total", "1m 1s", "$0.50", "77k"]);
}

/// Twelve calls, from `Automation 0` on, with what each cost.
fn twelve_calls(cost_of: impl Fn(u32) -> f64, total: f64) -> Value {
    let calls: Vec<Value> = (0..12)
        .map(|number| {
            background_call(json!({
                "callId": format!("call-{number}"),
                "automationName": format!("Automation {number}"),
                "automationType": "notify",
                "outcome": "skipped",
                "startedAt": format!("2026-10-13T04:{}:00.000Z", 10 + number),
                "durationMs": 4_000,
                "costUsd": cost_of(number),
                "tokens": 13_000,
            }))
        })
        .collect();
    let totals = call_totals(Some(48_000), Some(total), Some(156_000));
    with(
        with_totals(json!({ "backgroundCalls": totals })),
        json!({ "backgroundCalls": calls }),
    )
}

pub fn ten_calls() {
    let app = reported(twelve_calls(|_| 0.003, 0.036)).open_usage();
    let rows = app.call_rows();
    expect(&rows).to_have_count(10);
    // Without a reason the tip would only say again what the pill says.
    expect(&rows.nth(0).get_by_test_id("completed-call-outcome"))
        .to_have_accessible_description("");
    app.get_by_test_id("completed-background-calls-toggle")
        .click();
    expect(&rows).to_have_count(12);
}

#[track_caller]
fn expect_automations(names: &Locator, numbers: impl Iterator<Item = u32>) {
    let wanted: Vec<String> = numbers
        .map(|number| format!("Automation {number}"))
        .collect();
    let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
    expect(names).to_have_texts(&wanted);
}

pub fn sorts_before_the_cut() {
    // The last call costs by far the most. The others cost a little more from one to the next.
    let cost_of = |number: u32| match number {
        11 => 0.5,
        _ => 0.001 * f64::from(number + 1),
    };
    let app = reported(twelve_calls(cost_of, 0.566)).open_usage();
    let rows = app.call_rows();
    let names = rows.get_by_test_id("completed-call-label");
    let toggle = app
        .calls()
        .get_by_test_id("completed-background-calls-toggle");

    // The most expensive one is among the two that are left out.
    expect(&rows).to_have_count(10);
    expect_automations(&names, 0..10);
    expect(&toggle).to_have_text("Show all 12");

    // Sorted, it leads, and the two cheapest are left out.
    app.calls()
        .get_by_test_id("completed-background-calls-sort-cost")
        .click();
    expect(&rows).to_have_count(10);
    expect_automations(&names, (2..12).rev());
    expect(&toggle).to_have_text("Show all 12");

    toggle.click();
    expect(&rows).to_have_count(12);
    expect_automations(&names, (0..12).rev());
    toggle.click();
    expect(&rows).to_have_count(10);
    expect_automations(&names, (2..12).rev());
}

pub fn conversations_out_of_order() {
    // The run of the second conversation is between the two of the first, and the report has the second one first.
    let main = [
        first_run(),
        run(
            "leg-3",
            "04:30",
            Some(3.1),
            Some(600_000),
            40,
            &[executing()],
        ),
    ];
    let isolated = [run(
        "review-1",
        "04:14",
        Some(16.74),
        Some(1_415_000),
        274,
        &[review()],
    )];
    let app = reported(with_conversations(
        &[conversation(ISOLATED, &isolated), conversation(MAIN, &main)],
        run_totals(3, Some(2_737_000), Some(21.69), 337, 0),
    ))
    .open_usage();
    let rows = app.run_rows();
    expect(&rows).to_have_count(3);
    expect(&pills(&rows)).to_have_texts(&["0407afe2", "096842a0", "0407afe2"]);
    expect(&rows.locator("td:nth-last-child(2)")).to_have_texts(&["$1.85", "$16.74", "$3.10"]);
}

pub fn one_grid() {
    let mut report = full_report();
    // With a compaction, Runs has one column more than the other table and cannot stand in line with it.
    report["conversations"][0]["runs"][1]["compactionCount"] = json!(0);
    let app = reported(report).open();
    app.get_by_role(&Role::named("button", "Maximize dialog"))
        .click();
    app.open_usage();
    // A column of Runs, and the one of Background calls that begins at the same place.
    let pairs = [
        ("Started", "Started"),
        ("Model", "Model"),
        ("Effort", "Effort"),
        ("Permissions", "Outcome"),
        ("Runtime", "Runtime"),
        ("Cost", "Cost"),
        ("Tool calls", "Tokens"),
    ];
    let furthest = || {
        let apart = app.page.evaluate_with(
            "(pairs) => {
              const starts = (id) => new Map([...document.querySelectorAll(`[data-testid=\"${id}\"] thead th`)]
                .map((header) => [header.textContent, header.getBoundingClientRect().left]));
              const [runs, agents, calls] = ['completed-runs', 'completed-agents', 'completed-background-calls'].map(starts);
              const apart = pairs.map(([one, other]) => Math.abs(runs.get(one) - calls.get(other)));
              apart.push(Math.abs(agents.get('Model') - runs.get('Started')));
              return apart.some(Number.isNaN) ? null : Math.max(...apart);
            }",
            pairs,
        );
        apart.as_f64()
    };
    // The window grows for a moment first.
    poll(furthest).until(|apart| apart.is_some_and(|apart| apart < 2.0));
}

pub fn no_runs() {
    let app = Completed {
        without_summary: true,
        ..Completed::default()
    }
    .open_usage();
    expect(&app.get_by_test_id("completed-no-runs")).to_be_visible();
    expect(&app.tab("Conversation")).to_be_visible();
}
