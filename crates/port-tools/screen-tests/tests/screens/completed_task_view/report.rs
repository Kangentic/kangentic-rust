//! What the core tells about a completed task: its route through the columns, its runs, its agents and its calls in the background.
//!
//! The core adds up all totals. A report here has totals that were written by hand, so the cases look at how a total is shown, and not at
//! the sum.
use serde_json::{Value, json};

pub const SESSION: &str = "abc12345-6789-4def-abcd-000000000001";
/// The conversation that goes on from column to column.
pub const MAIN: &str = "0407afe2-1111-2222-3333-444444444444";
/// The one that Code Review has for itself.
pub const ISOLATED: &str = "096842a0-5555-6666-7777-888888888888";

pub const fn minutes(count: u64) -> u64 {
    count * 60_000
}

/// A moment of the day on which the task ran.
pub fn at(time: &str) -> String {
    format!("2026-10-13T{time}:00.000Z")
}

/// The same with these fields put over its own.
pub fn with(mut base: Value, changes: Value) -> Value {
    if let Value::Object(changes) = changes {
        for (name, value) in changes {
            base[name] = value;
        }
    }
    base
}

fn column(id: &str, name: &str, color: &str) -> Value {
    json!({ "swimlaneId": id, "name": name, "color": color, "icon": null, "role": null })
}

pub fn planning() -> Value {
    column("lane-planning", "Planning", "#8b5cf6")
}

pub fn executing() -> Value {
    column("lane-executing", "Executing", "#3b82f6")
}

pub fn review() -> Value {
    column("lane-review", "Code Review", "#f59e0b")
}

/// How long an agent was active in a part of the task, and how long it waited, in milliseconds. `None` is a part of which the core
/// has neither.
pub fn split(part: Value, times: Option<(u64, u64)>) -> Value {
    let (active, waiting) = times.unzip();
    with(part, json!({ "activeMs": active, "waitingMs": waiting }))
}

/// One stay in a column.
pub fn stay(started: &str, duration: u64) -> Value {
    json!({ "startedAt": at(started), "durationMs": duration })
}

/// A column of the route, with all stays in it.
pub fn passed(column: Value, total: u64, stays: &[Value]) -> Value {
    with(column, json!({ "totalMs": total, "visits": stays }))
}

/// One run of a conversation. `None` is a figure that the run never recorded.
pub fn run(
    id: &str,
    started: &str,
    cost: Option<f64>,
    runtime: Option<u64>,
    tool_calls: u32,
    columns: &[Value],
) -> Value {
    json!({
        "recordId": id,
        "agent": "claude",
        "startedAt": at(started),
        "exitCode": null,
        "model": "Opus 5.5",
        "effort": "xhigh",
        "permissionMode": "plan",
        "costUsd": cost,
        "runtimeMs": runtime,
        "toolCallCount": tool_calls,
        "compactionCount": 0,
        "toolBreakdown": [],
        "columns": columns,
    })
}

pub fn conversation(id: &str, runs: &[Value]) -> Value {
    let isolated = if id == ISOLATED {
        review()
    } else {
        Value::Null
    };
    json!({ "conversationId": id, "isolatedColumn": isolated, "runs": runs })
}

/// The totals of the full report. That of the agents is what the strip shows as the cost.
pub fn totals() -> Value {
    json!({
        "runs": run_totals(3, Some(6_037_000), Some(42.78), 538, 1),
        "agents": {
            "inputTokens": 1_187_524,
            "outputTokens": 266_900,
            "cacheReadTokens": 78_240_000,
            "toolCallCount": 550,
            "costUsd": 47.58,
        },
        // `call-1` answered two automations and counts once.
        "backgroundCalls": call_totals(Some(37_500), Some(0.007), Some(25_900)),
    })
}

pub fn run_totals(
    count: u32,
    runtime: Option<u64>,
    cost: Option<f64>,
    tool_calls: u32,
    compactions: u32,
) -> Value {
    json!({
        "runCount": count,
        "runtimeMs": runtime,
        "costUsd": cost,
        "toolCallCount": tool_calls,
        "compactionCount": compactions,
    })
}

pub fn call_totals(duration: Option<u64>, cost: Option<f64>, tokens: Option<u64>) -> Value {
    json!({ "durationMs": duration, "costUsd": cost, "tokens": tokens })
}

/// `tokens` are those in, those out, and those read from the cache.
fn agent(
    kind: &str,
    effort: &str,
    tokens: Option<[u64; 3]>,
    tool_calls: u32,
    cost: Option<f64>,
) -> Value {
    json!({
        "kind": kind,
        "model": "Opus 5.5",
        "effort": effort,
        "conversationCount": 1,
        "inputTokens": tokens.map(|[input, _, _]| input),
        "outputTokens": tokens.map(|[_, output, _]| output),
        "cacheReadTokens": tokens.map(|[_, _, cached]| cached),
        "toolCallCount": tool_calls,
        "costUsd": cost,
    })
}

pub fn main_agent() -> Value {
    let tokens = Some([984_498, 233_000, 76_600_000]);
    agent("main", "xhigh", tokens, 264, Some(26.04))
}

pub fn isolated_agent(cost: Option<f64>) -> Value {
    let tokens = Some([203_026, 33_900, 1_640_000]);
    agent("isolated", "xhigh", tokens, 274, cost)
}

/// Its turns are not those of the task, so it has no tokens.
pub fn design_agent(cost: f64) -> Value {
    agent("design", "high", None, 12, Some(cost))
}

/// A call to an agent in the background, with these fields put over a check of a condition.
pub fn background_call(fields: Value) -> Value {
    let usual = json!({
        "callId": null,
        "job": "condition_check",
        "column": null,
        "automationName": null,
        "automationType": null,
        "condition": null,
        "outcome": null,
        "reason": null,
        "startedAt": at("04:10"),
        "model": "Haiku 5.5",
        "effort": "low",
        "durationMs": null,
        "costUsd": null,
        "tokens": null,
    });
    with(usual, fields)
}

fn background_calls() -> Vec<Value> {
    // One check that answered two automations.
    let shared = json!({
        "callId": "call-1",
        "column": executing(),
        "durationMs": 5_100,
        "costUsd": 0.004,
        "tokens": 14_800,
    });
    vec![
        background_call(json!({
            "callId": "call-title",
            "job": "task_title",
            "startedAt": at("03:03"),
            "durationMs": 2_400,
            "costUsd": 0.001,
            "tokens": 2_100,
        })),
        with(
            background_call(shared.clone()),
            json!({
                "automationName": "Apply findings",
                "automationType": "send_message",
                "condition": "The final message lists findings.",
                "outcome": "ran",
                "reason": "The reply lists two findings.",
            }),
        ),
        with(
            background_call(shared),
            json!({
                "automationName": "On to Code Review",
                "automationType": "move_to_column",
                "condition": "The work is finished.",
                "outcome": "skipped",
                "reason": "The reply still lists findings to apply.",
            }),
        ),
        background_call(json!({
            "callId": "call-2",
            "column": review(),
            "automationName": "On to Testing",
            "automationType": "move_to_column",
            "condition": "The verdict reads Ready.",
            "outcome": "error",
            "reason": "The Automation agent could not check the condition: timed out",
            "startedAt": at("04:37"),
            "durationMs": 30_000,
            "costUsd": 0.002,
            "tokens": 9_000,
        })),
    ]
}

fn session_summary() -> Value {
    json!({
        "sessionId": SESSION,
        "totalCostUsd": 47.58,
        "designAgentCostUsd": 4.8,
        "totalInputTokens": 93_000_000,
        "totalOutputTokens": 282_000,
        "modelDisplayName": "Opus 5.5",
        "durationMs": 7_020_000,
        "toolCallCount": 630,
        "compactionCount": 1,
        "linesAdded": 789,
        "linesRemoved": 103,
        "filesChanged": 13,
        "taskCreatedAt": at("03:00"),
        "startedAt": at("03:04"),
        "exitedAt": at("05:03"),
        "exitCode": 0,
        "toolBreakdown": [tool("Read", 82, 13_100)],
    })
}

/// How often a tool was called, and how long all of it took.
pub fn tool(name: &str, calls: u32, duration: u64) -> Value {
    json!({
        "toolName": name,
        "callCount": calls,
        "totalDurationMs": duration,
        "interruptedCount": 0,
    })
}

/// Three columns, of which the task was in Executing twice and for a moment a third time. Two conversations, three agents, and calls in
/// the background. The task is from before the app noted when an agent is active.
pub fn full_report() -> Value {
    let route = [
        passed(planning(), minutes(20), &[stay("03:04", minutes(20))]),
        passed(
            executing(),
            minutes(60),
            &[
                stay("03:24", minutes(50)),
                stay("04:30", minutes(10)),
                stay("04:45", 20_000),
            ],
        ),
        passed(review(), minutes(24), &[stay("04:14", minutes(24))]),
    ];
    let second = with(
        run(
            "leg-2",
            "03:18",
            Some(24.19),
            Some(3_900_000),
            241,
            &[planning(), executing()],
        ),
        json!({
            "compactionCount": 1,
            "toolBreakdown": [tool("Edit", 61, 8_900), tool("Grep", 38, 9_400)],
        }),
    );
    let reviewed = run(
        "review-1",
        "04:14",
        Some(16.74),
        Some(1_415_000),
        274,
        &[review()],
    );
    let conversations = [
        conversation(MAIN, &[first_run(), second]),
        conversation(
            ISOLATED,
            &[with(reviewed, json!({ "permissionMode": "auto" }))],
        ),
    ];
    let files: Vec<String> = (0..10)
        .map(|index| format!("src/file-{index}.ts"))
        .collect();
    json!({
        "summary": session_summary(),
        "startedAt": at("03:04"),
        "endedAt": at("05:03"),
        "route": route,
        "conversations": conversations,
        "agents": [main_agent(), isolated_agent(Some(16.74)), design_agent(4.8)],
        "agentTokenSource": "ledger",
        "backgroundCalls": background_calls(),
        "totals": totals(),
        "knowledge": {
            "commits": [commit()],
            "commitCount": 1,
            "changedFiles": files,
            "changedFileCount": 10,
        },
        "summaryState": { "kind": "written", "text": "Fixed the blank bottom strip." },
        "activity": null,
    })
}

pub fn first_run() -> Value {
    run(
        "leg-1",
        "03:04",
        Some(1.85),
        Some(722_000),
        23,
        &[planning()],
    )
}

pub fn commit() -> Value {
    json!({
        "sha": "f9a8d40aabbccdd",
        "subject": "fix(terminal): drop the blank bottom strip",
        "committedAt": at("05:03"),
    })
}
