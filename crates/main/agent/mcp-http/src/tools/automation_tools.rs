//! `automation-tools.ts`: what happens when a task enters a column, each time its agent finishes a turn
//! there, and when it leaves.

use std::sync::Arc;

use kangentic_mcp_server::schema::{
    Schema, SchemaExt, array, boolean, number, object, one_of, record, string, union, unknown,
};
use kangentic_mcp_server::{Access, Definition};
use kangentic_shared_content::automations::manifest::stable_automation_types;

use crate::request::context::CallFacts;
use crate::request::forward::{Forward, board_selector, project_selector};
use crate::request::project_resolver::RequestResolver;
use crate::request::toolbox::Toolbox;

/// The types an agent may write. `send_command` is what an older skill calls `send_message`.
fn automation_types() -> Vec<String> {
    let mut types: Vec<_> = stable_automation_types()
        .map(|kind| kind.to_string())
        .collect();
    types.push("send_command".to_owned());
    types
}

/// `AUTOMATION_ROW_SCHEMA`: one automation, in the shape `kangentic.json` has it. The command checks what
/// `condition` and `filter` hold.
fn automation_row() -> Schema {
    object()
        .field(
            "id",
            string().optional().describe(
                "Existing automation id, to keep this row's identity and run history across the write. \
                Read it from the row's line in kangentic_list_automations. Omit it for a new row.",
            ),
        )
        .field(
            "name",
            string().max(200).describe(
                "Label for this automation, unique on its column ignoring case. Shown in the Column \
                Manager and in the run log.",
            ),
        )
        .field(
            "type",
            one_of(automation_types()).describe(
                "What this automation does. send_message types a message at the column's agent; run_script \
                runs a shell script in the task's worktree; webhook calls a URL; notify raises a desktop \
                notification; move_to_column (on \"turn_end\" only) moves the task to another column with \
                a message for the agent there, and ends the list.",
            ),
        )
        .field(
            "on",
            one_of(["enter", "turn_end", "exit"]).optional().describe(
                "When it runs: \"enter\" as a task ENTERS this column, \"turn_end\" each time the \
                column's agent FINISHES A TURN there, \"exit\" as the task LEAVES. Defaults to \
                \"enter\". On enter, To Do runs only notify and webhook, and Done runs those plus \
                run_script, in the project checkout after the worktree is removed. Neither runs \
                \"turn_end\" rows, and a row either can never run is refused.",
            ),
        )
        .field(
            "enabled",
            boolean()
                .optional()
                .describe("Defaults to true. A switched-off automation stays in the list and is skipped."),
        )
        .field(
            "condition",
            union([string().max(2000).into(), record(string(), unknown())])
                .nullable()
                .optional()
                .describe(
                    "When the row runs: a Text match, an Agent evaluation, or both in one object ({ \
                    \"text\": ..., \"agent\": ... }), and every kind given must hold. The Text match is \
                    checked first, so a miss costs no agent call. A no is not a run: the row is checked \
                    again next time. Omit or null to always run.\n- { \"agent\": \"the review found work \
                    the implementer can do\" }: Agent evaluation, a sentence the Automation agent judges \
                    before the row runs. Needs an Automation agent set up in Settings > Workflows.\n- { \
                    \"text\": \"Ready for *\" } or { \"text\": [\"Ready for *\", \"!Ready for review\"] }: \
                    Text match, checked in code with no agent call, against the last line the agent writes \
                    when its turn ends. \"turn_end\" rows only. Any case, punctuation and markdown \
                    ignored; * matches any text, and without one a pattern must match the whole line; a \
                    leading ! means not. The row runs when the line matches any plain pattern and no ! \
                    pattern; with only ! patterns, on any line but those. Up to 20 patterns of 500 \
                    characters.\n- { \"text\": { \"from\": \"user\", \"patterns\": [\"signed off*\", \
                    \"!*not signed off*\"] } }: Text match on the messages the user sent in the turn \
                    instead of the agent's line, same patterns. Start the plain pattern with the phrase, \
                    because \"*signed off*\" also matches a question that mentions it. Each message is \
                    judged on its own, and the newest one that matches any pattern decides. Messages \
                    Kangentic typed never count. A forward row of this kind makes the column a person's \
                    gate: the agent never moves the card out of it. \"from\": \"agent\" is the same as the \
                    short form.\nA plain string is still read as { \"agent\": ... }.",
                ),
        )
        .field(
            "filter",
            record(string(), unknown()).nullable().optional().describe(
                "Which tasks the row runs for, checked in code before anything else: { \"priorities\": \
                [\"High\", \"Urgent\"], \"labels\": [\"openspec\"] }. priorities are this project's \
                priority level names (any case); labels are task labels. Each list matches any of its \
                values, either may be left out, and both must match when both are given. A kind may \
                instead be { \"with\": [...], \"without\": [...] }: with matches any of its values, \
                without matches a task that has none of them ({ \"labels\": { \"without\": [\"bug\"] } \
                } runs for every task not labeled bug). A task that does not match leaves no run \
                behind. Omit or null for every task.",
            ),
        )
        .field(
            "finalLine",
            string().max(500).nullable().optional().describe(
                "Legacy: the old key for condition: { \"text\": ... }, one pattern, a leading ! \
                ignored as it was then. Prefer condition.text. Give this or condition, not both.",
            ),
        )
        .field(
            "maxRuns",
            number().int().min(1).nullable().optional().describe(
                "Frequency: the most times this row may run on one task, counted across every visit to \
                the column since a person last moved the task to another column (a drag on the board, \
                a move from the phone) or it last left Done. A move an agent makes, \
                kangentic_move_task included, or an automation or workflow makes keeps the count, \
                which is what holds a review loop to its round-trip limit. Omit or null for no limit.",
            ),
        )
        .field(
            "message",
            string().max(4000).optional().describe(
                "send_message: the text typed at the agent. move_to_column: the message for the agent \
                in the column the task moves to (optional). Supports template variables ({{title}}, \
                {{taskNumber}}, {{baseBranch}}, {{fromColumn}}, {{toColumn}}, and on \"turn_end\" \
                {{agentReply}}, the agent's final message of its turn).",
            ),
        )
        .field(
            "targetColumn",
            string().max(200).optional().describe(
                "move_to_column: the destination column's name. Omit for the next column (on the \
                task's route in a workflow, else on the board). On a workflow task, a column ahead of \
                the task that its route does not visit, skipped or past its last column, moves it to \
                the next column on its route instead. From the route's last column that is Done.",
            ),
        )
        .field(
            "mode",
            one_of(["immediate", "deferred"]).optional().describe(
                "send_message: \"immediate\" types it as soon as the agent is ready, \"deferred\" \
                waits for the agent to finish its current turn.",
            ),
        )
        .field(
            "script",
            string().max(8000).optional().describe(
                "run_script: the script body, run in the task's worktree (or the project checkout when \
                it has none, and always on Done's \"enter\"). Every template variable is also exported \
                as a KANGENTIC_* environment variable, which is the quoting-safe way to read one.",
            ),
        )
        .field(
            "timeoutMinutes",
            number()
                .int()
                .min(1)
                .max(120)
                .optional()
                .describe("run_script: give up after this many minutes. Defaults to 10."),
        )
        .field(
            "url",
            string()
                .max(2000)
                .optional()
                .describe("webhook: the URL to call."),
        )
        .field(
            "method",
            one_of(["GET", "POST", "PUT"])
                .optional()
                .describe("webhook: defaults to POST."),
        )
        .field(
            "body",
            string()
                .max(8000)
                .optional()
                .describe("webhook: request body. Empty sends the default JSON envelope."),
        )
        .field(
            "headers",
            string()
                .max(4000)
                .optional()
                .describe("webhook: one per line, as \"Name: Value\"."),
        )
        .field(
            "title",
            string()
                .max(200)
                .optional()
                .describe("notify: the notification title. Defaults to {{title}}."),
        )
        .field(
            "promptTemplate",
            string().max(8000).optional().describe(
                "spawn_agent (legacy, cannot be created): the prompt a legacy Start agent row spawns \
                with.",
            ),
        )
        .describe(
            "One automation. The type's own fields sit flat on this object beside name/type/on/enabled.",
        )
}

/// `caller_task_id` is the task whose agent calls.
pub fn register(
    tools: &mut Toolbox,
    resolver: &Arc<RequestResolver>,
    caller_task_id: Option<&str>,
) {
    let caller = CallFacts {
        is_agent: true,
        task_id: caller_task_id.map(str::to_owned),
        ..CallFacts::default()
    };
    tools.forward(
        resolver,
        Definition::new("kangentic_list_automations")
            .description(
                "Read what happens when a task enters a column, each time its agent finishes a turn there, \
                and when it leaves: the ordered On task enter, On agent turn end and On task exit \
                automations, their types, settings, Conditions (an agent's judgment, or a Text match on \
                the agent's final line) and Frequency limits, whether each one can actually run, and each \
                row's id. Omit `column` to read the whole board, which is the right first call for \"what \
                does this board do\". Pair with kangentic_set_automations to change them.",
            )
            .arguments(
                object()
                    .field(
                        "column",
                        string().optional().describe(
                            "Column name (case-insensitive, e.g. \"Code Review\"). Omit to read every \
                            column.",
                        ),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("list_automations", "Failed to list automations")
            .or_null(["column"])
            .pass(["board"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_set_automations")
            .description(
                "Replace one column's automations WHOLESALE. The array you pass becomes that column's \
                entire list, in order, so read the current rows with kangentic_list_automations first and \
                send them back with your change applied. Pass [] to remove them all. Array order is the \
                run order within each trigger group. Carry each existing row's `id` through so it keeps \
                its identity and run history, which is what Frequency limits count. A row with no id keeps \
                the identity of the row with the same name ignoring case, type and \"on\", or is created \
                fresh. So carry the id when you rename a row or change its type or \"on\". Names must be \
                unique within the column, ignoring case.",
            )
            .arguments(
                object()
                    .field(
                        "column",
                        string().describe("Column name (case-insensitive) whose automations to replace."),
                    )
                    .field(
                        "automations",
                        array(automation_row()).max(50).describe(
                            "The column's complete new list, in run order. This REPLACES what is there.",
                        ),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("set_automations", "Failed to set automations")
            .pass(["column", "board", "automations"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_get_automation_runs")
            .description(
                "Read the automation run log: what ran, when, whether it succeeded, and why it did not. \
                This is how to answer \"did my automation work\" and how to see a failure's detail after \
                the fact. Ask by task (everything that ran for one card) or by column (every run of that \
                column's automations). A run left \"interrupted\" was in flight when Kangentic last quit; \
                the shutdown path is synchronous, so it could not be finished, and nothing is retried \
                automatically. An On task enter message reads \"interrupted\" too when a later move \
                cancelled it before it was sent, and \"failed\" when its delivery failed after it was \
                recorded as sent.",
            )
            .arguments(
                object()
                    .field(
                        "task",
                        string().optional().describe(
                            "Task id or #number. Returns every automation run recorded for that task, \
                            newest first.",
                        ),
                    )
                    .field(
                        "column",
                        string().optional().describe(
                            "Column name. Returns runs of the automations that column holds now, \
                            newest first.",
                        ),
                    )
                    .field(
                        "limit",
                        number()
                            .int()
                            .min(1)
                            .max(50)
                            .optional()
                            .describe("Maximum runs to return. Defaults to 50."),
                    )
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        Forward::to("get_automation_runs", "Failed to read automation runs")
            .or_null(["task", "column"])
            .pass(["board", "limit"]),
    );
    tools.forward(
        resolver,
        Definition::new("kangentic_run_automation")
            .description(
                "Run ONE automation now, against the named task's CURRENT state. Use it to retry a failed \
                automation or to test one you just wrote. Current state, not the state of the move that \
                first ran it: the task may have moved since, and template variables such as {{toColumn}} \
                resolve against where it is now, while {{fromColumn}} and {{trigger}} resolve empty \
                because there is no move. It writes a fresh run row either way. It will NOT start an \
                agent, so a send_message automation on a task with no live session is recorded skipped \
                rather than spawning one. An On task exit send_message automation is refused: it was for \
                the agent the task left that column with, and the task's session now belongs to the column \
                it moved to. A move_to_column automation moves the task, but only while the task is still \
                in that automation's column. A move_to_column automation aimed at To Do or Done, run on \
                another task, is refused when that task holds running work, as kangentic_move_task refuses \
                it. The error names what would be lost, and you ask the user.",
            )
            .arguments(
                object()
                    .field(
                        "column",
                        string().describe("Column name the automation belongs to."),
                    )
                    .field(
                        "automation",
                        string().describe(
                            "Automation name on that column (case-insensitive). Read the names from \
                            kangentic_list_automations.",
                        ),
                    )
                    .field("task", string().describe("Task id or #number to run it against."))
                    .field("board", board_selector())
                    .field("project", project_selector()),
            )
            .access(Access::Mutating),
        Forward::to("run_automation", "Failed to run the automation")
            .pass(["column", "board", "automation", "task"])
            .by(&caller),
    );
}
