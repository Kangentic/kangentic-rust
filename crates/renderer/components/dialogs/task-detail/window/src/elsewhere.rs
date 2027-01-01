//! What crates that are not here yet own. `open` in `Cargo.toml` names each original.

use dioxus::prelude::*;
use kangentic_i18n::Message;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AnswerSetupGap, BrowserCrashKind, BrowserPaneVisibility,
    ConversationTabRequest, GitDiffStatus, GitTaskChangesResult, OrUnknown, PerToolStat,
    PermissionMode, PopOutTaskParams, SerializedWorkspaceWindowKind, Task, TaskArtifact,
    TaskArtifactChanges, TaskRunMode,
};
use kangentic_ui_common::badges::icon_badge::IconBadgeKind;
use kangentic_ui_common::marks::activity_mark::ActivityMarkName;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_kit::icon::IconData;
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_stores_board::sessions::PaneViewMode;
use kangentic_ui_utils_text::tasks::worktree_placement::{HintPart, WorktreeBlocker};

/// A window inside this one, as `useWindowStore` lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenWindow {
    pub kind: SerializedWorkspaceWindowKind,
    /// The task or the session it shows.
    pub anchor: String,
    pub z_index: i64,
}

/// What `sourceRequirements` has to know of the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceRequirementsInput {
    pub knowledge_graph_supported: bool,
    pub semantic_enabled: bool,
    pub answer_capable_agents: usize,
    pub agent_setup: Option<AnswerSetupGap>,
    pub agent_chosen: bool,
}

/// How a changed file is marked: an entry of `FILE_STATUS_CONFIG`.
#[derive(Debug, Clone, PartialEq)]
pub struct FileStatusLook {
    pub icon: IconData,
    pub color_class: &'static str,
    pub label: Message,
}

/// The properties of `ToolBreakdownPopover`. It opens below its button.
#[derive(Clone)]
pub struct ToolBreakdown {
    pub trigger: ElementRef,
    pub rows: Vec<PerToolStat>,
    pub onclose: Callback<()>,
    pub test_id: &'static str,
}

/// What the Conversation tab of a finished task shows: `useConversationState` and `ConversationBody` in one.
///
/// It does not follow new messages, and its tab ids start with `completed-conversation-route`.
#[derive(Debug, Clone, PartialEq)]
pub struct CompletedConversation {
    pub project_id: String,
    pub anchor_session_id: String,
    /// `requestKey`
    pub request_key: String,
    pub tab_request: Option<ConversationOpen>,
    pub is_focused: bool,
}

/// A wish to see one part of a conversation. The same wish again is another one, with another number.
#[derive(Debug, Clone, PartialEq)]
pub struct ConversationOpen {
    pub target: ConversationTabRequest,
    pub number: u32,
}

/// The properties `ChangesPanel` gets from a task's window.
#[derive(Clone, PartialEq)]
pub struct TaskChangesPanel {
    pub entity_id: String,
    pub is_focused: bool,
    pub scroll_key: String,
    pub project_path: String,
    pub worktree_path: Option<String>,
    pub base_branch: String,
    pub task: Shared<Task>,
    /// For `popOutParams` and `filePopOutParams` alike.
    pub pop_out_params: Option<PopOutTaskParams>,
    pub completed_changes: Option<Shared<GitTaskChangesResult>>,
    /// How it stands beside the agent's terminal. `None` where it has the whole place.
    pub split: Option<ChangesSplit>,
}

/// How the changes stand beside the agent's terminal.
///
/// Never give a component `if expanded { oncollapse } else { onexpand }` as one property. When a property goes from one
/// callback to another, dioxus makes the first handle point to the second, for everyone who holds it: `onexpand` would
/// collapse from then on. Call the right one inside a closure.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangesSplit {
    pub mode: PaneViewMode,
    pub onexpand: Callback<()>,
    pub oncollapse: Callback<()>,
    /// `paneSettleCount`: goes up each time the window has finished moving the panel's edge.
    pub settle_count: u32,
    /// Whether the panel is on screen. A window that is kept but not shown watches no git.
    pub showing: bool,
}

/// What a task's Designer does. There is none for a task without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignerState {
    Working,
    /// It stopped at something only a person can answer.
    Asking,
    Waiting,
}

/// The properties of a `TerminalTab` in a task's window: the active one, which lets Escape go to the window while
/// the pointer is outside it, and takes a new size at once.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskTerminal {
    pub session_id: String,
    pub task_id: String,
    /// Opens a link in the browser beside the terminal, where the window has one.
    pub link_browser: Option<Callback<String>>,
}

/// The properties of a `BrowserPane`.
///
/// It is drawn at one place for as long as the window keeps it, shown or hidden. Its page is lost when its element
/// is taken away or moved, so give one component whose outer element never changes.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskBrowserPane {
    pub session_id: String,
    pub task_id: String,
    /// The folder the agent works in.
    pub cwd: String,
    /// The task's own project, which need not be the open one.
    pub project_id: Option<String>,
    pub visibility: BrowserPaneVisibility,
}

/// The properties of a `ShellPane`.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskShellPane {
    pub session_id: String,
    pub mode: PaneViewMode,
    pub onexpand: Callback<()>,
    pub oncollapse: Callback<()>,
    pub pop_out_params: Option<PopOutTaskParams>,
}

/// What `useTaskSplitResize` gives: where the edge between the terminal and the panel beside it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaskSplitResize {
    /// The terminal's part of the width.
    pub ratio: f64,
    pub is_resizing: bool,
    pub onresizestart: Callback<MouseEvent>,
}

/// The properties of a `ToggleSwitch`.
#[derive(Debug, Clone, PartialEq)]
pub struct ToggleSwitch {
    pub checked: bool,
    pub onchange: Callback<bool>,
    pub aria_label: String,
    pub test_id: &'static str,
}

/// The properties of a `BranchPicker` in the line under a dialog's title: its variant `subtitle`.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleBranchPicker {
    /// Empty for the default one.
    pub value: String,
    pub default_branch: String,
    pub onchange: Callback<String>,
    pub project_id: Option<String>,
}

/// The properties of a `PromptsPopover`.
#[derive(Clone)]
pub struct PromptsPopover {
    pub open: bool,
    /// Hears whether the trigger takes the focus back.
    pub onclose: Callback<bool>,
    pub trigger: ElementRef,
    pub menu_id: String,
    pub project_path: Option<String>,
    /// Hears the id of a prompt.
    pub onpick: Callback<String>,
    pub test_id: &'static str,
    pub option_test_id_prefix: &'static str,
}

/// The properties of a `PromptsFlyout`, an item of a menu.
#[derive(Debug, Clone, PartialEq)]
pub struct PromptsFlyout {
    pub project_path: Option<String>,
    /// Hears the id of a prompt.
    pub onpick: Callback<String>,
    /// Closes the menu it is in.
    pub onclose: Callback<()>,
    pub test_id_prefix: &'static str,
}

/// The properties of an `ArtifactsField`.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactsField {
    pub task_id: String,
    pub artifacts: Vec<TaskArtifact>,
    pub changes: TaskArtifactChanges,
    pub onchange: Callback<TaskArtifactChanges>,
}

/// What a task says instead of its column. `None` is what the column says.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskOverrides {
    pub run_mode: OrUnknown<TaskRunMode>,
    pub profile_id: Option<String>,
    pub agent_override: Option<String>,
    pub model_override: Option<String>,
    pub effort_override: Option<String>,
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
}

/// The properties of an `AdvancedOverridesSection` in a task's form.
///
/// The original gives a setter for each field. Here `onchange` hears all of them, so a change of the agent that also
/// clears the model is one.
#[derive(Debug, Clone, PartialEq)]
pub struct AdvancedOverrides {
    pub swimlane_id: String,
    pub overrides: TaskOverrides,
    pub onchange: Callback<TaskOverrides>,
}

/// The first part of a `TaskBranchRow`.
#[derive(Debug, Clone, PartialEq)]
pub enum BranchName {
    /// A task that has not started, whose branch can still get any name.
    Typed {
        name: String,
        onchange: Callback<String>,
        /// The name it gets when none is typed.
        placeholder: String,
        error: Option<String>,
        hint: Vec<HintPart>,
    },
    /// A task that has. `None` when it runs in the project's folder.
    Fixed(Option<String>),
}

/// The properties of a `TaskBranchRow`.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskBranchRow {
    pub name: BranchName,
    pub base_branch: String,
    pub onbasebranch: Callback<String>,
    /// Can be empty.
    pub default_base_branch: String,
    pub effective_worktree: bool,
    pub onuseworktree: Callback<bool>,
    pub show_worktree: bool,
    pub worktree_blocker: Option<WorktreeBlocker>,
}

/// A function that gives an `Element` draws a component of its own. It calls no hook itself, because a window
/// calls it only while it shows that part. A function whose name starts with `use_` is a hook.
pub trait Elsewhere {
    /// `useWindowStore.getState().windows`, in the order they were opened.
    fn open_windows(&self) -> Vec<OpenWindow>;
    /// `openKnowledgeGraphSettings`
    fn open_knowledge_graph_settings(&self);
    /// `sourceRequirements(input).summaries`: what is missing before a summary can be written.
    fn summary_requirement(&self, input: SourceRequirementsInput) -> Option<String>;
    /// `FILE_STATUS_CONFIG[status]`
    fn file_status(&self, status: GitDiffStatus) -> FileStatusLook;
    /// `AutomationIcon`
    fn automation_icon(&self, name: &str, size: f64, class: &'static str) -> Element;
    /// `ToolBreakdownPopover`
    fn tool_breakdown_popover(&self, popover: ToolBreakdown) -> Element;
    /// `ArtifactsChip`
    fn artifacts_chip(&self, task: &Shared<Task>, test_id: &'static str) -> Element;
    /// `taskArtifactCount`
    fn task_artifact_count(&self, task: &Task) -> usize;
    /// `ConversationBody` over `useConversationState`
    fn completed_conversation(&self, conversation: CompletedConversation) -> Element;
    /// `ChangesPanel`
    fn changes_panel(&self, panel: TaskChangesPanel) -> Element;
    /// `ToggleSwitch`
    fn toggle_switch(&self, switch: ToggleSwitch) -> Element;
    /// `BranchPicker`
    fn subtitle_branch_picker(&self, picker: SubtitleBranchPicker) -> Element;
    /// `ChangesPanelSkeleton`
    fn changes_panel_skeleton(&self) -> Element;
    /// `agentActivityMark`: the mark an agent wears.
    fn agent_activity_mark(
        &self,
        activity: Option<ActivityState>,
        reason: Option<&ActivityReason>,
    ) -> ActivityMarkName;
    /// `useDesignerState`. The project is empty while none is open.
    fn use_designer_state(&self, project_id: &str, task_id: &str) -> Option<DesignerState>;
    /// `useTaskSplitResize`
    fn use_task_split_resize(&self, task_id: &str, container: &ElementRef) -> TaskSplitResize;
    /// `scheduleWindowTerminalResize`: every terminal takes the size of its pane once what is drawn now is there.
    fn schedule_window_terminal_resize(&self);
    /// `TerminalTab`
    fn terminal(&self, terminal: TaskTerminal) -> Element;
    /// `ContextBar`
    fn context_bar(&self, session_id: &str, agent_fallback: Option<&str>) -> Element;
    /// `PreSpawnContextBar`
    fn pre_spawn_context_bar(&self, task_id: &str) -> Element;
    /// `QueuedContextBar`
    fn queued_context_bar(&self, task: &Shared<Task>) -> Element;
    /// `BrowserPane`
    fn browser_pane(&self, pane: TaskBrowserPane) -> Element;
    /// `ShellPane`
    fn shell_pane(&self, pane: TaskShellPane) -> Element;
    /// `prFixCount` over `usePrChecks`: what an agent could fix on the task's pull request.
    fn use_pr_fix_count(&self, task: &Shared<Task>, project_id: Option<&str>) -> usize;
    /// `usePromptSender().toTask`. It tells of a failure itself.
    fn send_prompt_to_task(&self, task_id: &str, prompt_id: &str, project_id: Option<&str>);
    /// `PromptsPopover`
    fn prompts_popover(&self, popover: PromptsPopover) -> Element;
    /// `PromptsFlyout`
    fn prompts_flyout(&self, flyout: PromptsFlyout) -> Element;
    /// The window of this task or terminal is in front and could open its browser. The answer is dropped when that is over.
    /// The original makes the page at the press. The port's browser takes longer to make one, so it is made ahead.
    fn expect_browser(&self, _task_id: &str, _project_id: &str) -> Subscription {
        Subscription::new(|| {})
    }
    /// `browserBadgeKind`
    fn browser_badge_kind(&self, crash: Option<BrowserCrashKind>, driving: bool) -> IconBadgeKind;
    /// `ArtifactsField`
    fn artifacts_field(&self, field: ArtifactsField) -> Element;
    /// `AdvancedOverridesSection`
    fn advanced_overrides(&self, overrides: AdvancedOverrides) -> Element;
    /// `TaskBranchRow`
    fn task_branch_row(&self, row: TaskBranchRow) -> Element;
    /// `DescriptionLimitNote`: by how many characters a description is too long, and nothing for zero.
    fn description_limit_note(&self, overage: usize) -> Element;
}
