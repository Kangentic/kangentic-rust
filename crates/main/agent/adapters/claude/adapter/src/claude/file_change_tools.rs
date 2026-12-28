//! `file-change-tools.ts`

use kangentic_agent_launch::hooks::FileChangeTool;

/// `CLAUDE_FILE_CHANGE_TOOLS`: Claude's tools that change a file, each with the field that names it.
#[must_use]
pub fn claude_file_change_tools() -> Vec<FileChangeTool> {
    [
        ("Edit", "file_path"),
        ("Write", "file_path"),
        ("MultiEdit", "file_path"),
        ("NotebookEdit", "notebook_path"),
    ]
    .map(|(tool, path_field)| FileChangeTool {
        tool: tool.to_owned(),
        path_field: path_field.to_owned(),
    })
    .into()
}
