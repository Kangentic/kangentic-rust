//! `background-shell-tools.ts`: an agent says that a shell it left running is a service, not work it waits on.

use std::sync::Arc;

use indexmap::IndexSet;
use kangentic_activity_tracking::background_shell::looks_like_shell_id;
use kangentic_activity_tracking::{BackgroundShellServiceOutcome, ServiceMark};
use kangentic_mcp_server::schema::{SchemaExt, array, object, string};
use kangentic_mcp_server::{Access, Definition, ToolResult};
use kangentic_shared_domain::activity_engine::NO_ACTIVITY_HOLD_FLAG;
use kangentic_shared_domain::js::stringify;
use serde::Deserialize;
use serde_json::json;

use crate::request::toolbox::Toolbox;

/// The sessions, as far as this tool needs them.
pub trait BackgroundShellSessions: Send + Sync {
    /// Each shell with what became of it, or `None` when the session does not run.
    fn mark_background_shells_as_services(
        &self,
        session_id: &str,
        shell_ids: &[String],
    ) -> Option<Vec<BackgroundShellServiceOutcome>>;

    /// Whether the session's agent reports its background commands. Only then does it get the tool.
    fn reports_background_commands(&self, session_id: &str) -> bool;
}

fn describe_outcome(entry: &BackgroundShellServiceOutcome) -> String {
    let shell_id = &entry.shell_id;
    match entry.outcome {
        ServiceMark::Marked => {
            format!(
                "{shell_id}: marked as a service. It keeps running, and the task no longer waits on it."
            )
        }
        ServiceMark::AlreadyMarked => format!("{shell_id}: already marked as a service."),
        ServiceMark::Pending => format!(
            "{shell_id}: Kangentic is not tracking this shell by that id. If its start has not been read yet, it is marked as a service when it is."
        ),
    }
}

fn mark(
    sessions: &dyn BackgroundShellSessions,
    caller: Option<&str>,
    shell_ids: &[String],
) -> ToolResult {
    let malformed: Vec<_> = shell_ids
        .iter()
        .filter(|shell_id| !looks_like_shell_id(shell_id))
        .map(|shell_id| stringify(&json!(shell_id)))
        .collect();
    if !malformed.is_empty() {
        return ToolResult::error(format!(
            "Not a background shell id: {}. Pass the id your background command returned, which is letters, digits, \"-\" or \"_\". Nothing was changed.",
            malformed.join(", ")
        ));
    }
    let Some(caller) = caller.filter(|caller| !caller.is_empty()) else {
        return ToolResult::error(
            "This tool marks shells of the Kangentic task session that calls it, and this connection does not come from one. Nothing was changed.",
        );
    };
    let unique: IndexSet<String> = shell_ids.iter().cloned().collect();
    let unique: Vec<String> = unique.into_iter().collect();
    match sessions.mark_background_shells_as_services(caller, &unique) {
        None => ToolResult::error(
            "Kangentic has no running session for this connection, so nothing was changed.",
        ),
        Some(outcomes) => {
            let lines: Vec<_> = outcomes.iter().map(describe_outcome).collect();
            ToolResult::text(lines.join("\n"))
        }
    }
}

/// `caller_session_id` comes from the caller's address, so an agent marks only its own shells.
pub fn register(
    tools: &mut Toolbox,
    sessions: Arc<dyn BackgroundShellSessions>,
    caller_session_id: Option<&str>,
) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        shell_ids: Vec<String>,
    }
    let caller = caller_session_id.map(str::to_owned);
    tools.add(
        Definition::new("kangentic_mark_background_service")
            .description(format!(
                "Mark background shells you started as services meant to keep running after your turn, \
                such as a dev server or a watcher, rather than work you are waiting on. Kangentic \
                shows your task as working, and holds the column's turn-end automations, until every \
                background shell you started exits; a marked shell no longer counts, and it keeps \
                running. Do not mark a build or test run you are waiting for. Call this as soon as you \
                start such a service in the background, or put {NO_ACTIVITY_HOLD_FLAG} in its command \
                when you start it. Pass the shell ids your background commands returned."
            ))
            .arguments(object().field(
                "shellIds",
                array(string()).min(1).max(10).describe(
                    "Background shell ids, as your background command returned them (the \
                    shell, task or process id).",
                ),
            ))
            .access(Access::Mutating),
        move |call| {
            let answer = call
                .parse::<Input>()
                .map(|input| mark(&*sessions, caller.as_deref(), &input.shell_ids));
            async move { Ok(answer?) }
        },
    );
}
