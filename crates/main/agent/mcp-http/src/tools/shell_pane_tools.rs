//! `shell-pane-tools.ts`: an agent reads the shell the user has open beside it. It never types into it.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use kangentic_mcp_server::schema::{SchemaExt, number, object};
use kangentic_mcp_server::{Access, Definition, ToolResult};
use kangentic_shared_domain::js::{length, trim_end};
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::ShellPaneOwner;

use crate::error::ToolError;
use crate::js::{Arguments, after};
use crate::request::caller_task::McpCaller;
use crate::request::toolbox::Toolbox;

const SHELL_OUTPUT_DEFAULT_LINES: usize = 200;
/// Escape sequences and redraws take room the text does not.
const RAW_CHARS_PER_LINE: usize = 400;

/// The sessions, as far as this tool needs them.
pub trait ShellPanes: Send + Sync {
    /// The session of the shell this owner has open.
    fn find_live_shell_pane(&self, project_id: &str, owner: &ShellPaneOwner) -> Option<String>;

    /// The end of what a session printed, escape sequences included. `tail_chars` counts UTF-16 units.
    fn raw_scrollback(
        &self,
        session_id: &str,
        tail_chars: usize,
    ) -> BoxFuture<'static, Result<String, ToolError>>;
}

/// The shell beside the caller: its task's, or its Command Terminal's.
#[must_use]
pub fn shell_owner_of_caller(caller: &McpCaller) -> Option<ShellPaneOwner> {
    if let Some(slot) = &caller.command_terminal_slot {
        return Some(ShellPaneOwner::CommandTerminal { slot: slot.clone() });
    }
    let task_id = caller.task_id.clone()?;
    Some(ShellPaneOwner::Task { task_id })
}

/// What a line shows once each carriage return went back to its start and the text after it was written over
/// what was there.
fn draw_redraws(line: &str) -> String {
    line.split('\r').fold(String::new(), |shown, segment| {
        segment.to_owned() + &after(&shown, length(segment))
    })
}

/// The last lines of a shell's output as plain text. The first line of output that was cut may start in the
/// middle, so it is left out.
#[must_use]
pub fn tail_shell_output(raw_output: &str, line_count: usize, is_cut: bool) -> String {
    let plain = strip_ansi_control_codes(raw_output);
    let mut lines: Vec<String> = plain
        .split('\n')
        .map(|line| trim_end(&draw_redraws(line.strip_suffix('\r').unwrap_or(line))).to_owned())
        .collect();
    if is_cut && lines.len() > 1 {
        lines.remove(0);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines[lines.len().saturating_sub(line_count)..].join("\n")
}

/// The caller comes from the request's address, so an agent reads only the shell beside it.
pub fn register(
    tools: &mut Toolbox,
    panes: Arc<dyn ShellPanes>,
    project_id: &str,
    caller: &McpCaller,
) {
    let owner = shell_owner_of_caller(caller);
    let project_id = project_id.to_owned();
    tools.add(
        Definition::new("kangentic_get_shell_output")
            .description(
                "Read the recent output of the shell pane beside you: the plain terminal the user opens \
                next to your session in a task window or a Command Terminal, where they run their own \
                commands. Use it when the user points you at something in their shell, such as an error or \
                a test run. You can only read it; you cannot type into it.",
            )
            .arguments(
                object()
                    .field(
                        "lines",
                        number()
                            .int()
                            .min(1)
                            .max(1000)
                            .optional()
                            .describe("How many of the last lines to return. Default 200, at most 1000."),
                    ),
            )
            .access(Access::ReadOnly),
        move |call| {
            let line_count = call.arguments.whole("lines").unwrap_or(SHELL_OUTPUT_DEFAULT_LINES);
            let tail_chars = line_count * RAW_CHARS_PER_LINE;
            let shell = owner
                .as_ref()
                .map(|owner| panes.find_live_shell_pane(&project_id, owner));
            let output = shell
                .as_ref()
                .and_then(Option::as_ref)
                .map(|shell| panes.raw_scrollback(shell, tail_chars));
            let has_owner = shell.is_some();
            async move {
                if !has_owner {
                    return Ok(ToolResult::error(
                        "This tool reads the shell pane of the Kangentic task or Command Terminal that calls it, and this connection does not come from one.",
                    ));
                }
                let Some(output) = output else {
                    return Ok(ToolResult::error(
                        "No shell pane is open beside this session. The user opens one with the Shell button in the window header.",
                    ));
                };
                let raw_output = output.await?;
                let output = tail_shell_output(&raw_output, line_count, length(&raw_output) >= tail_chars);
                if output.is_empty() {
                    return Ok(ToolResult::text(
                        "The shell pane is open but has printed nothing yet.",
                    ));
                }
                Ok(ToolResult::text(output))
            }
        },
    );
}
