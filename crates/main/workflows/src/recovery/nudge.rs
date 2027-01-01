//! The words that get a stopped agent going again: `nudgeMessage` of `workflow-recovery.ts`.

use kangentic_activity_tracking::background_shell::BACKGROUND_HOLD_ID;
use kangentic_shared_domain::activity_engine::MARK_BACKGROUND_SERVICE_TOOL;
use kangentic_shared_domain::js;

use crate::engine::memory_gate::GateMemoryReading;
use crate::service::home::given;
use crate::turn::needs_owner::WORKFLOW_NEEDS_OWNER_LINE;
use crate::turn::no_changes::WORKFLOW_NO_CHANGES_LINE;
use crate::turn::step::short_command;
use crate::turn::step_condition::WorkflowBlocker;

/// The longest message, in UTF-16 units.
const NUDGE_MAX_UNITS: usize = 960;
/// The background commands that are named. Only these have their output measured.
pub(crate) const NUDGE_SHELLS_NAMED: usize = 2;
const NUDGE_COMMAND_CHARS: usize = 80;
const GIBIBYTE: f64 = 1024.0 * 1024.0 * 1024.0;

/// A background command that still runs.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenShellFact {
    pub id: String,
    pub command: Option<String>,
    pub age_ms: f64,
    pub output_bytes: Option<f64>,
}

/// A task of the same workflow that is merged by now.
#[derive(Debug, Clone, PartialEq)]
pub struct LandedSibling {
    pub number: f64,
    pub title: String,
}

/// What an agent is told of its step.
#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct NudgeInput {
    pub column_name: String,
    pub reason: Option<String>,
    /// The agent left work running that it waited for.
    pub left_running: bool,
    pub blockers: Vec<WorkflowBlocker>,
    /// The app started the agent again after a restart.
    pub restarted: bool,
    pub memory: GateMemoryReading,
    pub landed_siblings: Vec<LandedSibling>,
    pub base_branch: String,
    pub open_shells: Vec<OpenShellFact>,
    /// The agent has the tool that marks a background command as a service.
    pub can_mark_services: bool,
    /// The step is done, and its move waits for the background commands.
    pub holds_move: bool,
    /// The name of the column that the held move goes to.
    pub held_move_to: Option<String>,
}

/// The message, short enough to type into a terminal. The commands go first when it is too long, then what runs
/// and what landed.
#[must_use]
pub fn nudge_message(input: &NudgeInput) -> String {
    let full = compose(input, &input.open_shells, &input.landed_siblings, true);
    if js::length(&full) <= NUDGE_MAX_UNITS {
        return full;
    }
    let without_commands = compose(input, &input.open_shells, &input.landed_siblings, false);
    if js::length(&without_commands) <= NUDGE_MAX_UNITS {
        return without_commands;
    }
    let short = compose(input, &[], &[], false);
    if js::length(&short) <= NUDGE_MAX_UNITS {
        return short;
    }
    // The original counts whole characters here, and units above.
    short.chars().take(NUDGE_MAX_UNITS).collect()
}

fn compose(
    input: &NudgeInput,
    shells: &[OpenShellFact],
    siblings: &[LandedSibling],
    with_commands: bool,
) -> String {
    let base = typeable(&input.base_branch);
    let column = typeable(&input.column_name);
    let shells = shell_sentences(shells, with_commands, input.can_mark_services);
    let owner_line = format!(
        "If only the owner can settle what you are stuck on (a change from the plan, something the owner must weigh in on, or a decision between options), end on the line \"{WORKFLOW_NEEDS_OWNER_LINE}\". Otherwise act on it. If no change is needed and the branch is empty, end on the line \"{WORKFLOW_NO_CHANGES_LINE}\"."
    );
    if input.holds_move {
        let target = given(input.held_move_to.as_ref())
            .map(|name| format!(" to {}", typeable(name)))
            .unwrap_or_default();
        let mut parts = vec![format!(
            "The {column} step is done, and the task moves on{target} at your next turn end with no background command of yours running."
        )];
        parts.extend(shells);
        parts.push("Then end your turn.".to_owned());
        parts.push(owner_line);
        return parts.join(" ");
    }
    let mut instructions = Vec::new();
    if input.restarted {
        instructions.push("Kangentic restarted, so the background commands you started before it (such as a gate run) were stopped. Start them again.".to_owned());
    }
    if input.blockers.contains(&WorkflowBlocker::Resource) {
        let free = input
            .memory
            .free_bytes
            .map(|bytes| format!(" ({} GB free)", js::to_fixed(bytes.get() / GIBIBYTE, 1)))
            .unwrap_or_default();
        instructions.push(format!(
            "The machine has memory to spare again{free}. Run what was stopped or failed on load again, one run at a time."
        ));
    }
    if input.blockers.contains(&WorkflowBlocker::MainFailsToo) {
        instructions.push(format!(
            "Run the failing tests on a separate clean checkout of {base} to check, leaving this branch as it is. Record the ones that fail there too, and that {base} fails them: those are not this step's to fix. Fix any that pass on {base}, then carry on."
        ));
    }
    let siblings = siblings.iter().map(|sibling| {
        format!(
            "Task #{} ({}) merged into {base} since this step began.",
            sibling.number,
            typeable(&sibling.title)
        )
    });
    let mut parts = Vec::new();
    if instructions.is_empty() {
        let why = sentence(input.reason.as_deref().unwrap_or_default());
        let why = if why.is_empty() {
            ".".to_owned()
        } else {
            format!(": {why}")
        };
        parts.push(format!("The {column} step is not done yet{why}"));
        parts.extend(siblings);
        parts.extend(shells);
        parts.push(
            if input.left_running {
                "Check on the work you left running and carry on from where you stopped."
            } else {
                "Carry on from where you stopped."
            }
            .to_owned(),
        );
    } else {
        parts.push(format!("The {column} step is not done yet."));
        parts.extend(instructions);
        parts.extend(siblings);
        parts.extend(shells);
    }
    parts.push("Go ahead with this step's own work without asking first.".to_owned());
    parts.push(owner_line);
    parts.join(" ")
}

fn shell_sentences(
    shells: &[OpenShellFact],
    with_commands: bool,
    can_mark_services: bool,
) -> Vec<String> {
    let Some(first) = shells.first() else {
        return Vec::new();
    };
    let is_one = shells.len() == 1;
    let still_running = if is_one && first.id == BACKGROUND_HOLD_ID {
        format!(
            "Background work you started is still running ({}).",
            describe_age(first.age_ms)
        )
    } else {
        let named: Vec<String> = shells
            .iter()
            .take(NUDGE_SHELLS_NAMED)
            .map(|shell| {
                let command = given(shell.command.as_ref())
                    .filter(|_| with_commands)
                    .map(|command| format!(", {}", quote_command(command)))
                    .unwrap_or_default();
                let output = shell
                    .output_bytes
                    .map(|bytes| format!(", output file {bytes} bytes"))
                    .unwrap_or_default();
                format!(
                    "{}{command} (running {}{output})",
                    typeable(&shell.id),
                    describe_age(shell.age_ms)
                )
            })
            .collect();
        let more = match shells.len().saturating_sub(NUDGE_SHELLS_NAMED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let (subject, verb) = if is_one {
            ("Your background command", "is")
        } else {
            ("Your background commands", "are")
        };
        format!("{subject} {}{more} {verb} still running.", named.join("; "))
    };
    let advice = if can_mark_services {
        format!(
            "If it waits on input or is no longer needed, stop it. If it is a service meant to keep running, or has already ended, mark it with {MARK_BACKGROUND_SERVICE_TOOL}."
        )
    } else {
        "If it waits on input or is no longer needed, stop it. Otherwise let it finish.".to_owned()
    };
    vec![
        still_running,
        "It is this session's own work, even if a subagent started it.".to_owned(),
        advice,
    ]
}

fn quote_command(command: &str) -> String {
    let short = short_command(&typeable(command), NUDGE_COMMAND_CHARS);
    format!("\"{}\"", short.replace('"', "'"))
}

fn describe_age(age_ms: f64) -> String {
    let minutes = (age_ms / 60_000.0).floor();
    if minutes < 60.0 {
        return format!("{minutes} min");
    }
    let hours = (minutes / 60.0).floor();
    let rest = minutes % 60.0;
    if rest == 0.0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {rest}m")
    }
}

/// The text with one full stop at its end, or nothing.
fn sentence(text: &str) -> String {
    let text = typeable(text);
    if text.ends_with("...") {
        return text;
    }
    // Every space is a plain one by now.
    let trimmed = text.trim_end_matches(['.', '!', ' ']);
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}.")
    }
}

/// Text on one line with no key in it that a terminal would act on.
fn typeable(text: &str) -> String {
    let without_keys = text.replace(char::is_control, " ");
    js::trim(&js::join_spaces(&without_keys)).to_owned()
}
