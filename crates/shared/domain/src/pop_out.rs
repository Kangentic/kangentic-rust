//! The windows a part of the app can open in: their keys, titles, sizes and messages.

use kangentic_i18n::{Message, msg, text};
use kangentic_shared_types::{
    Number, PopOutDescriptor, PopOutKind, PopOutTaskParams, ShellPaneOwner, StringEnum, ipc,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n::LocalizedText;
use crate::js;
use kangentic_shared_types::text_enum;

/// Tells a new window on its command line what to show.
pub const POPOUT_ARG_PREFIX: &str = "--kangentic-popout=";
/// Tells a window on its command line that it is built ahead of its open, and of which kind.
pub const POPOUT_WARM_ARG_PREFIX: &str = "--kangentic-popout-warm=";

const SHELL_COMMAND_TERMINAL_PREFIX: &str = "command-terminal.";

/// The params of a shell's window. A Command Terminal's slot takes the task id's place, behind a prefix no
/// task id has.
#[must_use]
pub fn shell_pop_out_params(project_id: &str, owner: &ShellPaneOwner) -> PopOutTaskParams {
    PopOutTaskParams {
        project_id: project_id.to_owned(),
        task_id: match owner {
            ShellPaneOwner::Task { task_id } => task_id.clone(),
            ShellPaneOwner::CommandTerminal { slot } => {
                format!("{SHELL_COMMAND_TERMINAL_PREFIX}{slot}")
            }
        },
    }
}

/// The other way round from [`shell_pop_out_params`].
#[must_use]
pub fn shell_pane_owner_from_pop_out_params(params: &PopOutTaskParams) -> ShellPaneOwner {
    match params.task_id.strip_prefix(SHELL_COMMAND_TERMINAL_PREFIX) {
        Some(slot) => ShellPaneOwner::CommandTerminal {
            slot: slot.to_owned(),
        },
        None => ShellPaneOwner::Task {
            task_id: params.task_id.clone(),
        },
    }
}

text_enum! {
    /// What a window belongs to. A global one is open once, a project's once for each project.
    pub enum PopOutScope {
        Global = "global",
        Task = "task",
        Project = "project",
    }
}

#[must_use]
pub const fn pop_out_scope(kind: PopOutKind) -> PopOutScope {
    match kind {
        PopOutKind::Stats
        | PopOutKind::Monitor
        | PopOutKind::KnowledgeGraph
        | PopOutKind::Workflows => PopOutScope::Global,
        PopOutKind::CommandTerminal => PopOutScope::Project,
        PopOutKind::Changes
        | PopOutKind::Browser
        | PopOutKind::ChangesFile
        | PopOutKind::Shell
        | PopOutKind::TaskDetail => PopOutScope::Task,
    }
}

/// A file's two sides, for its window to draw before it has read them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopOutChangesFileSeed {
    pub file_path: String,
    pub original: String,
    pub modified: String,
    pub language: String,
}

/// The longest seed, in UTF-16 units of both sides together.
pub const CHANGES_FILE_SEED_MAX_CHARS: usize = 256_000;

/// The seed, when it is one for this file and is not too long.
#[must_use]
pub fn changes_file_seed_for(seed: &Value, file_path: &str) -> Option<PopOutChangesFileSeed> {
    let seed = seed
        .is_object()
        .then(|| PopOutChangesFileSeed::deserialize(seed).ok())??;
    let length = js::length(&seed.original) + js::length(&seed.modified);
    (seed.file_path == file_path && length <= CHANGES_FILE_SEED_MAX_CHARS).then_some(seed)
}

fn task_scoped_key(kind: PopOutKind, project_id: &str, task_id: &str) -> String {
    format!("{kind}:{project_id}:{task_id}")
}

/// What there is one window of. A second open with the same key finds the first window.
#[must_use]
pub fn pop_out_instance_key(descriptor: &PopOutDescriptor) -> String {
    let kind = descriptor.kind();
    match descriptor {
        PopOutDescriptor::Stats {}
        | PopOutDescriptor::Monitor {}
        | PopOutDescriptor::KnowledgeGraph {}
        | PopOutDescriptor::Workflows(_) => kind.as_str().to_owned(),
        PopOutDescriptor::CommandTerminal(params) => format!("{kind}:{}", params.project_id),
        PopOutDescriptor::Changes(params)
        | PopOutDescriptor::Browser(params)
        | PopOutDescriptor::Shell(params) => {
            task_scoped_key(kind, &params.project_id, &params.task_id)
        }
        PopOutDescriptor::ChangesFile(params) => format!(
            "{}:{}",
            task_scoped_key(kind, &params.project_id, &params.task_id),
            params.file_path
        ),
        PopOutDescriptor::TaskDetail(params) => {
            task_detail_pop_out_key(&params.project_id, &params.task_id)
        }
    }
}

#[must_use]
pub fn task_detail_pop_out_key(project_id: &str, task_id: &str) -> String {
    task_scoped_key(PopOutKind::TaskDetail, project_id, task_id)
}

/// The task a window's key names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PopOutTaskKey<'a> {
    pub kind: PopOutKind,
    pub project_id: &'a str,
    /// For the browser, this can be the key of an owner that is not a task, with colons in it.
    pub task_id: &'a str,
}

/// Reads the key of a task's window.
#[must_use]
pub fn parse_pop_out_instance_key(key: &str) -> Option<PopOutTaskKey<'_>> {
    let mut segments = key.splitn(3, ':');
    let kind = PopOutKind::from_text(segments.next()?)?;
    let (project_id, rest) = (segments.next()?, segments.next()?);
    if pop_out_scope(kind) != PopOutScope::Task {
        return None;
    }
    let task_id = match kind {
        PopOutKind::Browser => rest,
        _ => rest.split(':').next()?,
    };
    (!project_id.is_empty() && !task_id.is_empty()).then_some(PopOutTaskKey {
        kind,
        project_id,
        task_id,
    })
}

/// Reads the key of a project's window, as its kind and the project's id.
#[must_use]
pub fn parse_project_pop_out_instance_key(key: &str) -> Option<(PopOutKind, &str)> {
    let (kind, project_id) = key.split_once(':')?;
    let kind = PopOutKind::from_text(kind)?;
    (pop_out_scope(kind) == PopOutScope::Project
        && !project_id.is_empty()
        && !project_id.contains(':'))
    .then_some((kind, project_id))
}

/// A window's size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WindowSize {
    pub width: u32,
    pub height: u32,
}

/// What every window of a kind has in common.
#[derive(Debug, Clone, Copy)]
pub struct PopOutSurface {
    pub kind: PopOutKind,
    /// The title until [`resolve_surface_title`] knows a better one.
    pub title: Message,
    pub default_bounds: WindowSize,
    pub min_size: WindowSize,
    /// Whether it shows web pages.
    pub needs_webview: bool,
    /// The messages of the main process it hears. A window gets no other.
    pub channels: &'static [&'static str],
    /// How many can be open at once.
    pub max_instances: Option<u32>,
    /// Whether one is kept ready ahead of its open.
    pub prewarm: bool,
}

impl PopOutSurface {
    #[must_use]
    pub const fn scope(&self) -> PopOutScope {
        pop_out_scope(self.kind)
    }
}

const fn surface(
    kind: PopOutKind,
    title: Message,
    default_bounds: (u32, u32),
    min_size: (u32, u32),
    needs_webview: bool,
    channels: &'static [&'static str],
) -> PopOutSurface {
    PopOutSurface {
        kind,
        title,
        default_bounds: WindowSize {
            width: default_bounds.0,
            height: default_bounds.1,
        },
        min_size: WindowSize {
            width: min_size.0,
            height: min_size.1,
        },
        needs_webview,
        channels,
        max_instances: None,
        prewarm: false,
    }
}

/// What every window with a microphone button hears.
pub const DICTATION_CHANNELS: [&str; 1] = [ipc::TRANSCRIBE_MODEL_PROGRESS];

/// `ipc` constants by name. `TRANSCRIBE_MODEL_PROGRESS` stands where the original has [`DICTATION_CHANNELS`].
macro_rules! channels {
    ($($name:ident)+) => { &[$(ipc::$name),+] };
}

#[must_use]
pub const fn pop_out_surface(kind: PopOutKind) -> PopOutSurface {
    match kind {
        PopOutKind::Stats => surface(
            kind,
            msg!("Usage Statistics"),
            (1100, 800),
            (640, 480),
            false,
            channels! {
                SESSION_USAGE SESSION_STATUS SESSION_REMOVED SESSION_ACTIVITY SESSION_EXIT SESSION_IDLE_TIMEOUT
                CONFIG_CHANGED TRANSCRIBE_MODEL_PROGRESS
            },
        ),
        PopOutKind::Changes => surface(
            kind,
            msg!("Changes"),
            (1000, 750),
            (560, 400),
            false,
            channels! { GIT_DIFF_CHANGED CONFIG_CHANGED TRANSCRIBE_MODEL_PROGRESS },
        ),
        PopOutKind::ChangesFile => PopOutSurface {
            max_instances: Some(8),
            prewarm: true,
            ..surface(
                kind,
                msg!("File Diff"),
                (900, 700),
                (480, 360),
                false,
                channels! { GIT_DIFF_CHANGED CONFIG_CHANGED TRANSCRIBE_MODEL_PROGRESS },
            )
        },
        PopOutKind::Browser => surface(
            kind,
            msg!("Browser"),
            (1200, 800),
            (480, 360),
            true,
            channels! { CONFIG_CHANGED TRANSCRIBE_MODEL_PROGRESS },
        ),
        PopOutKind::Monitor => surface(
            kind,
            msg!("Agent Monitor"),
            (1100, 800),
            (560, 400),
            false,
            channels! {
                MONITOR_CHANGED SESSION_ACTIVITY MONITOR_PEEK SESSION_MESSAGE_TRAIL SESSION_STATUS SESSION_REMOVED
                SESSION_EXIT SESSION_QUEUE_CHANGED CONFIG_CHANGED ARTIFACTS_CHANGED ARTIFACTS_PUBLISH_ENDED
                ARTIFACTS_BUILD_ENDED WORKFLOW_CHANGED TRANSCRIBE_MODEL_PROGRESS SESSION_USAGE SESSION_EVENT
                SESSION_FIRST_OUTPUT SESSION_PTY_RESIZED TASK_SPAWN_PROGRESS BROWSER_OFFSCREEN_SURFACES
                BROWSER_CRASHED_SURFACES AGENT_LIST_CHANGED
            },
        ),
        PopOutKind::KnowledgeGraph => surface(
            kind,
            msg!("Knowledge Graph"),
            (1200, 820),
            (720, 480),
            false,
            channels! {
                KNOWLEDGE_GRAPH_CHANGED KNOWLEDGE_GRAPH_BUILD_PROGRESS KNOWLEDGE_GRAPH_ANSWER_STREAM CONFIG_CHANGED
                TRANSCRIBE_MODEL_PROGRESS AGENT_LIST_CHANGED
            },
        ),
        PopOutKind::Workflows => surface(
            kind,
            msg!("Workflows"),
            (1280, 820),
            (820, 520),
            false,
            channels! {
                WORKFLOW_CHANGED SESSION_ACTIVITY SESSION_STATUS SESSION_REMOVED SESSION_EXIT SESSION_QUEUE_CHANGED
                SESSION_USAGE SESSION_EVENT SESSION_MESSAGE_TRAIL SESSION_FIRST_OUTPUT SESSION_PTY_RESIZED
                TASK_SPAWN_PROGRESS BROWSER_OFFSCREEN_SURFACES BROWSER_CRASHED_SURFACES CONFIG_CHANGED
                AGENT_LIST_CHANGED TRANSCRIBE_MODEL_PROGRESS
            },
        ),
        PopOutKind::TaskDetail => surface(
            kind,
            msg!("Task"),
            (1200, 820),
            (640, 420),
            true,
            channels! {
                ARTIFACTS_CHANGED ARTIFACTS_PUBLISH_ENDED ARTIFACTS_BUILD_ENDED ARTIFACTS_DESIGN_GUIDE_CHANGED
                MONITOR_CHANGED WORKFLOW_CHANGED
                SESSION_ACTIVITY SESSION_MESSAGE_TRAIL SESSION_STATUS SESSION_REMOVED SESSION_EXIT
                SESSION_QUEUE_CHANGED SESSION_USAGE SESSION_EVENT SESSION_FIRST_OUTPUT SESSION_PTY_RESIZED
                TASK_SPAWN_PROGRESS GIT_DIFF_CHANGED BROWSER_PANE_OPEN_REQUEST BROWSER_PANE_CLOSE_REQUEST
                BROWSER_OFFSCREEN_SURFACES BROWSER_CRASHED_SURFACES CONFIG_CHANGED AGENT_LIST_CHANGED
                TRANSCRIBE_MODEL_PROGRESS
            },
        ),
        PopOutKind::Shell => surface(
            kind,
            msg!("Shell"),
            (900, 600),
            (480, 300),
            false,
            channels! {
                SESSION_STATUS SESSION_REMOVED SESSION_EXIT SESSION_PTY_RESIZED CONFIG_CHANGED
                TRANSCRIBE_MODEL_PROGRESS
            },
        ),
        PopOutKind::CommandTerminal => surface(
            kind,
            msg!("Command Terminal"),
            (1180, 770),
            (900, 600),
            true,
            channels! {
                POPOUT_COMMAND_TERMINAL_REVEAL SESSION_STATUS SESSION_REMOVED SESSION_EXIT SESSION_USAGE
                SESSION_ACTIVITY SESSION_FIRST_OUTPUT SESSION_PTY_RESIZED GIT_DIFF_CHANGED
                COMMAND_TERMINAL_HISTORY_CHANGED CONFIG_CHANGED TRANSCRIBE_MODEL_PROGRESS BROWSER_PANE_OPEN_REQUEST
                BROWSER_PANE_CLOSE_REQUEST BROWSER_OFFSCREEN_SURFACES BROWSER_CRASHED_SURFACES AGENT_LIST_CHANGED
            },
        ),
    }
}

/// A task as a window's title names it: `#12 Fix the parser`.
#[must_use]
pub fn format_task_anchor(task_display_id: Number, task_title: &str) -> String {
    format!("#{task_display_id} {task_title}")
}

/// The title of one window.
#[must_use]
pub fn resolve_surface_title(descriptor: &PopOutDescriptor) -> LocalizedText {
    match descriptor {
        PopOutDescriptor::ChangesFile(params) => {
            let file_name = params.file_path.rsplit('/').next().unwrap_or_default();
            let task = format_task_anchor(params.task_display_id, &params.task_title);
            format!("{file_name} - {task}").into()
        }
        PopOutDescriptor::TaskDetail(params) => {
            format_task_anchor(params.task_display_id, &params.task_title).into()
        }
        PopOutDescriptor::CommandTerminal(params) => text!(
            "Command Terminal - {projectName}",
            projectName = params.project_name.as_str()
        )
        .into(),
        _ => pop_out_surface(descriptor.kind()).title.into(),
    }
}
