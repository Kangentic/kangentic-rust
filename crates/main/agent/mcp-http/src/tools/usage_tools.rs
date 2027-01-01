//! `usage-tools.ts`: the tokens and cost of agents, as the dashboard shows them.

use std::sync::Arc;

use kangentic_mcp_server::schema::{SchemaExt, boolean, object, one_of};
use kangentic_mcp_server::{Access, Definition, ToolResult};
use kangentic_shared_domain::js::stringify;
use serde_json::{Map, Value};

use crate::js::Arguments;
use crate::request::context::{CallFacts, CommandResponse};
use crate::request::forward::project_selector;
use crate::request::handler_helpers::with_project;
use crate::request::project_resolver::RequestResolver;
use crate::request::toolbox::Toolbox;

const COMMAND: &str = "get_usage_stats";

fn to_tool_result(response: CommandResponse) -> ToolResult {
    if !response.success {
        let error = response.error;
        return ToolResult::error(error.unwrap_or_else(|| "Failed to read usage stats".to_owned()));
    }
    let data = match &response.data {
        Value::Null => "{}".to_owned(),
        data => stringify(data),
    };
    match response.message.filter(|message| !message.is_empty()) {
        Some(message) => ToolResult::text(format!("{message}\n\n{data}")),
        None => ToolResult::text(data),
    }
}

pub fn register(tools: &mut Toolbox, resolver: &Arc<RequestResolver>) {
    let resolver = Arc::clone(resolver);
    tools.add(
        Definition::new("kangentic_get_usage_stats")
            .description(
                "Aggregated agent-usage statistics: the four token types (fresh input, output, cache \
                write, cache read), cost, burn rate ($/hr + tokens/hr), sessions, tool calls, line churn, \
                compactions, active time, and by-model / by-agent / by-effort / by-subagent-type \
                breakdowns - for one project or rolled up across every registered project. Reads the \
                durable usage ledgers, so totals survive task/session deletion; usage from in-flight \
                sessions is excluded until they finalize. Tokens are disjoint (never summed into one \
                total) and start at earliestTurnMs, which is later than the cost ledger on an install \
                predating per-turn capture. Cost is API-equivalent list price, not what a subscription was \
                billed. Token and burn-rate figures are the MAIN THREAD; Task-tool subagent usage is \
                reported additively in the subagent* KPI fields and bySubagentType, and its cost is \
                already inside totalCostUsd. For one task's subagent fan-out, use kangentic_get_task_stats \
                with a taskId. Pass includeSeries for bucketed token/cost time series (burn-rate and trend \
                charts).",
            )
            .arguments(
                object()
                    .field(
                        "period",
                        one_of(["live", "today", "week", "month", "all"])
                            .optional()
                            .describe(
                                "Time range. 'live' = the trailing 2 hours; 'today'/'week'/'month' start \
                                at the machine's local midnight / Monday / 1st of month. Default: 'all'.",
                            ),
                    )
                    .field(
                        "allProjects",
                        boolean().optional().describe(
                            "Roll up across every registered project, with per-project sub-totals. \
                            Takes precedence over project.",
                        ),
                    )
                    .field(
                        "includeSeries",
                        boolean().optional().describe(
                            "Include the bucketed token/cost time series in the response (larger). \
                            Default: false (KPIs + breakdowns only).",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        move |call| {
            let resolver = Arc::clone(&resolver);
            async move {
                let given = |name: &str| Some((name.to_owned(), call.arguments.get(name)?.clone()));
                let params =
                    |more: [Option<(String, Value)>; 3]| more.into_iter().flatten().collect::<Map<_, _>>();
                if call.arguments.flag("allProjects") {
                    let all = Some(("allProjects".to_owned(), Value::Bool(true)));
                    let params = params([given("period"), all, given("includeSeries")]);
                    let project = resolver.default_project();
                    let response = project.run(COMMAND, params, CallFacts::default()).await;
                    return Ok(to_tool_result(response));
                }
                with_project(&resolver, call.arguments.text("project"), |project| async move {
                    let id = Some(("projectId".to_owned(), Value::from(project.project_id.as_str())));
                    let params = params([given("period"), given("includeSeries"), id]);
                    let response = project.run(COMMAND, params, CallFacts::default()).await;
                    Ok(to_tool_result(response))
                })
                .await
            }
        },
    );
}
