//! What crates that are not here yet own. `open` in `Cargo.toml` names each original.

use dioxus::prelude::*;
use kangentic_i18n::Message;
use kangentic_shared_types::{
    AnswerSetupGap, ConversationTabRequest, GitDiffStatus, GitTaskChangesResult, PerToolStat,
    PopOutTaskParams, SerializedWorkspaceWindowKind, Task,
};
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_kit::icon::IconData;
use kangentic_ui_stores::Shared;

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

/// A function that gives an `Element` draws a component of its own. It calls no hook itself, because a window
/// calls it only while it shows that part.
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
}
