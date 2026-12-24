//! What other crates draw and do for the Command Terminal. Each is ported by a task that had not landed when this
//! crate was written, and `open` in `Cargo.toml` names them.

use dioxus::prelude::*;
use kangentic_ui_common::icon_badge::IconBadgeKind;
use kangentic_ui_common::portal::Draw;
use kangentic_ui_common::tooltip::TooltipRow;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;

/// The folder a terminal works in, as `useGitActions` wants it. It has no task and no worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTerminalCheckout {
    pub project_id: String,
    pub project_path: String,
    pub base_branch: String,
    pub session_id: Option<String>,
}

/// What a window shows of the git state of its folder: `useGitActions` with no pull request to fix.
#[derive(Clone)]
pub struct CommandTerminalGit {
    /// `changesBadgeKind(0, false, git.state)`
    pub changes_badge: Option<IconBadgeKind>,
    /// `useChangesFacts(0, false, git.state)`
    pub changes_facts: Vec<TooltipRow>,
    /// `GitMenuItems`, given what closes the menu.
    pub menu_items: Draw<Callback<()>>,
    /// The dialog that is open.
    pub dialogs: Option<Element>,
}

/// The components, hooks and functions of other crates. One named `use_` is a hook. The others that give an
/// `Element` draw a component of their own and call no hook themselves.
pub trait CommandTerminalOthers {
    /// `commandTerminalSummaryLabel`: how many terminals run, and whether one works or waits.
    fn command_terminal_summary_label(&self, count: usize, tone: CommandTerminalTone) -> String;
    /// `usePromptSender().toCommandTerminal`. It tells of a failure itself.
    fn send_prompt_to_command_terminal(&self, session_id: &str, prompt_id: &str);
    /// `closeBrowserForTask`. It tells of a failure itself.
    fn close_browser_for_task(&self, owner_key: &str, project_id: &str);
    /// `useGitActions(checkout, true)`
    fn use_git_actions(&self, checkout: Option<CommandTerminalCheckout>) -> CommandTerminalGit;
}
