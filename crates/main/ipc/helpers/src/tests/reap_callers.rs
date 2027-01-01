//! `TaskReapCaller` of `task-reap-failure-report.ts`: the word a report has for who looked for what a task left
//! running.

use crate::cleanup::task_cleanup::outside::ReapCaller;

#[test]
fn a_report_names_who_looked_as_the_original_does() {
    for (caller, word) in [
        (ReapCaller::DoneMove, "done_move"),
        (ReapCaller::TaskCleanup, "task_cleanup"),
        (ReapCaller::McpDelete, "mcp_delete"),
        (ReapCaller::ProjectDelete, "project_delete"),
        (ReapCaller::StartupSweep, "startup_sweep"),
        (ReapCaller::CommandTerminal, "command_terminal"),
        (ReapCaller::LostCommandTerminal, "lost_command_terminal"),
        (ReapCaller::LeftoverList, "leftover_list"),
    ] {
        assert_eq!(caller.as_str(), word);
    }
}
