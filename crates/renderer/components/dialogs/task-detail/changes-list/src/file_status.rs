//! How a changed file is marked: `file-status.ts`.

use kangentic_i18n::msg;
use kangentic_shared_types::GitDiffStatus;
use kangentic_ui_kit::icon::{ARROW_RIGHT, COPY, FILE_QUESTION_MARK, MINUS, PENCIL, PLUS};
use kangentic_ui_task_detail::elsewhere::FileStatusLook;

/// `FILE_STATUS_CONFIG[status]`
#[must_use]
pub fn file_status_config(status: GitDiffStatus) -> FileStatusLook {
    let (icon, color_class, label) = match status {
        GitDiffStatus::A => (
            PLUS,
            "text-green-400",
            msg!("Added", context: "file status"),
        ),
        GitDiffStatus::M => (
            PENCIL,
            "text-modified",
            msg!("Modified", context: "file status"),
        ),
        GitDiffStatus::D => (
            MINUS,
            "text-red-400",
            msg!("Deleted", context: "file status"),
        ),
        GitDiffStatus::R => (
            ARROW_RIGHT,
            "text-blue-400",
            msg!("Renamed", context: "file status"),
        ),
        GitDiffStatus::C => (
            COPY,
            "text-blue-400",
            msg!("Copied", context: "file status"),
        ),
        GitDiffStatus::U => (
            FILE_QUESTION_MARK,
            "text-green-300",
            msg!("Untracked", context: "file status"),
        ),
    };
    FileStatusLook {
        icon,
        color_class,
        label,
    }
}
