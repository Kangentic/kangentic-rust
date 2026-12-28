//! What an agent is told about the workflow its task is in.

use kangentic_shared_domain::activity_engine::MARK_BACKGROUND_SERVICE_TOOL;
use kangentic_shared_types::Number;

use super::escape_xml;

/// The last lines an agent can end a turn on, as the workflow engine reads them.
#[derive(Debug, Clone, Copy)]
pub struct WorkflowLines<'a> {
    /// `WORKFLOW_NEEDS_OWNER_LINE`
    pub needs_owner: &'a str,
    /// `WORKFLOW_NO_CHANGES_LINE`
    pub no_changes: &'a str,
}

#[derive(Debug, Clone, Default)]
pub struct WorkflowXmlInput {
    pub title: String,
    pub route: Vec<String>,
    pub column: Option<String>,
    /// The column an approved plan moves the task to, when this one plans.
    pub plan_exit_to: Option<String>,
    /// The columns of the route that run in a conversation of their own.
    pub own_conversation: Vec<String>,
    pub waits_for: Vec<WorkflowBlocker>,
    pub blocks: Vec<WorkflowDependent>,
}

/// A task this one is built on.
#[derive(Debug, Clone)]
pub struct WorkflowBlocker {
    pub number: Number,
    pub title: String,
    pub column: String,
    pub branch: Option<String>,
    pub pr_url: Option<String>,
}

/// A task that waits for this one.
#[derive(Debug, Clone)]
pub struct WorkflowDependent {
    pub number: Number,
    pub title: String,
    pub column: String,
}

fn filled(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.is_empty())
}

#[must_use]
pub fn build_workflow_xml(input: &WorkflowXmlInput, ending: WorkflowLines<'_>) -> String {
    let column = filled(input.column.as_ref());
    let mut lines = vec!["<workflow>".to_owned()];
    lines.push(format!("  <name>{}</name>", escape_xml(&input.title)));
    if !input.route.is_empty() {
        lines.push(format!(
            "  <route>{}</route>",
            escape_xml(&input.route.join(", "))
        ));
    }
    if let Some(column) = column {
        lines.push(format!("  <column>{}</column>", escape_xml(column)));
    }
    if !input.waits_for.is_empty() {
        lines.push("  <built_on>".to_owned());
        lines.extend(input.waits_for.iter().map(blocker_line));
        lines.push("  </built_on>".to_owned());
    }
    if !input.blocks.is_empty() {
        lines.push("  <waiting_on_this>".to_owned());
        lines.extend(input.blocks.iter().map(|dependent| {
            format!(
                "    <task number=\"{}\" column=\"{}\">{}</task>",
                dependent.number,
                escape_xml(&dependent.column),
                escape_xml(&dependent.title)
            )
        }));
        lines.push("  </waiting_on_this>".to_owned());
    }
    lines.push("  <how_this_runs>".to_owned());
    push_how_this_runs(&mut lines, input, column, ending);
    lines.push("  </how_this_runs>".to_owned());
    lines.push("</workflow>".to_owned());
    lines.join("\n")
}

fn blocker_line(blocker: &WorkflowBlocker) -> String {
    let branch = filled(blocker.branch.as_ref()).map(|branch| format!("branch {branch}"));
    let pull_request = filled(blocker.pr_url.as_ref()).map(|url| format!("PR {url}"));
    let extras: Vec<String> = branch.into_iter().chain(pull_request).collect();
    let extras = if extras.is_empty() {
        String::new()
    } else {
        format!(" ({})", escape_xml(&extras.join(", ")))
    };
    format!(
        "    <task number=\"{}\" column=\"{}\">{}{extras}</task>",
        blocker.number,
        escape_xml(&blocker.column),
        escape_xml(&blocker.title)
    )
}

fn push_how_this_runs(
    lines: &mut Vec<String>,
    input: &WorkflowXmlInput,
    column: Option<&String>,
    ending: WorkflowLines<'_>,
) {
    let WorkflowLines {
        needs_owner,
        no_changes,
    } = ending;
    lines.push("This task is one step of a workflow that runs without anyone watching. When your turn ends, an agent reads your final message to judge whether this column's work is done; if it is, the task moves on to the next column of its route by itself.".to_owned());
    lines.push("- End your turn only when this column's work is done (say what you did in your final message), or when only the owner can settle what you are stuck on. A turn that ends on a progress note stops the workflow until someone notices.".to_owned());
    lines.push(format!("- Only the owner can settle a change from the plan, something the owner must weigh in on, or a decision between options. For those, end your final message with the line \"{needs_owner}\". Anything else, such as a failing test, a busy machine or a step of your own work, is yours to act on without asking."));
    lines.push(format!("- If you have decided this task needs no change at all and nothing is left on its branch (no commits, a clean worktree), end your final message with the line \"{no_changes}\". Kangentic checks the branch and moves the task straight to Done. A question for the owner stays \"{needs_owner}\"."));
    lines.push(
        "- Put progress notes in the same message as your next tool call, not at the end of a turn."
            .to_owned(),
    );
    match (column, filled(input.plan_exit_to.as_ref())) {
        (Some(column), Some(plan_exit_to)) => {
            let (column, plan_exit_to) = (escape_xml(column), escape_xml(plan_exit_to));
            lines.push(format!("- {column} plans the work. Approving your plan moves the task on to {plan_exit_to} in this same turn. Do not move it yourself and do not end your turn there: carry straight on with {plan_exit_to}'s work."));
        }
        _ => lines.push("- When you know this column's work is done, you may move the task on yourself with kangentic_move_task, column \"next\".".to_owned()),
    }
    lines.extend(own_conversation_line(&input.own_conversation, column));
    if !input.blocks.is_empty() {
        lines.push(
            "- The tasks waiting on this one build on what you change. Keep what they depend on stable."
                .to_owned(),
        );
    }
    lines.push(format!("- If you leave a background command running after your turn (a dev server, a watcher) and you have the {MARK_BACKGROUND_SERVICE_TOOL} tool, mark it with that tool, or the task looks busy until it exits."));
}

fn own_conversation_line(own_conversation: &[String], column: Option<&String>) -> Option<String> {
    if let Some(column) = column.filter(|column| own_conversation.contains(column)) {
        return Some(format!(
            "- {} runs in a conversation of its own. The task's other columns continue its main conversation, which sees only the commits you make and is told your final message, so put in that message what they need to know.",
            escape_xml(column)
        ));
    }
    let names: Vec<String> = own_conversation
        .iter()
        .map(|name| escape_xml(name))
        .collect();
    let (last, others) = names.split_last()?;
    let (joined, runs, its, does) = if others.is_empty() {
        (last.clone(), "runs", "its", "does")
    } else {
        (
            format!("{} and {last}", others.join(", ")),
            "run",
            "their",
            "do",
        )
    };
    Some(format!(
        "- {joined} {runs} in a conversation of {its} own and {does} not see this one. The route's other columns continue this conversation, and are told what those columns did when they come back to it."
    ))
}
