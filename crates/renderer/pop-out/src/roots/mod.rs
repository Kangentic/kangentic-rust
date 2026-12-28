//! What each kind of window shows inside its frame.
//!
//! In the original the panel and the diff are loaded when they are first needed, and a spinner shows until then
//! (`changes-panel-loader.ts`, `changes-file-diff-pane-loader.ts`). Here they are part of the page.

mod changes_file_diff_pane;
mod pop_out_browser_root;
mod pop_out_changes_file_root;
mod pop_out_changes_root;
mod pop_out_command_terminal_root;
mod pop_out_knowledge_graph_root;
mod pop_out_monitor_root;
mod pop_out_shell_root;
mod pop_out_stats_root;
mod pop_out_task_detail_root;
mod pop_out_workflows_root;
mod prewarm_diff_editor;

use indexmap::IndexSet;
use kangentic_artifact_viewer::bridge::messages::sessions::SetFocused;
pub(super) use pop_out_browser_root::PopOutBrowserRoot;
pub(super) use pop_out_changes_file_root::PopOutChangesFileRoot;
pub(super) use pop_out_changes_root::PopOutChangesRoot;
pub(super) use pop_out_command_terminal_root::PopOutCommandTerminalRoot;
pub(super) use pop_out_knowledge_graph_root::PopOutKnowledgeGraphRoot;
pub(super) use pop_out_monitor_root::PopOutMonitorRoot;
pub(super) use pop_out_shell_root::PopOutShellRoot;
pub(super) use pop_out_stats_root::PopOutStatsRoot;
pub(super) use pop_out_task_detail_root::PopOutTaskDetailRoot;
pub(super) use pop_out_workflows_root::PopOutWorkflowsRoot;
pub(super) use prewarm_diff_editor::PrewarmDiffEditor;

use super::app::PopOutApp;

/// Tells this window and the main process which terminals it shows.
fn publish_focused_terminals(app: &PopOutApp, session_ids: Vec<String>) {
    let shown: IndexSet<String> = session_ids.iter().cloned().collect();
    app.focused_terminals.sync(&shown);
    drop(app.ask(SetFocused { session_ids }));
}
