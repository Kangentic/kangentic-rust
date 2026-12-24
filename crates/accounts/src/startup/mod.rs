//! How the sessions of a project start with the app: `src/main/transition-engine/session-startup/`.

mod auto_spawn;
mod error;
mod missing_worktree;
mod outside;
mod prepare;
mod resume_suspended;
mod task_update;
pub mod timing;
mod workflows;
mod worktrees;

pub use auto_spawn::{AutoSpawnOptions, FirstAgent, FirstAgentStarter, LostSessionScope, auto_spawn_tasks};
pub use error::StartupError;
pub use missing_worktree::{StartupWorktrees, can_recreate_worktree};
pub use outside::{
    ListedSession, McpEndpoint, PreflightCause, PreflightFailure, Recap, StartedSession, StartupApp,
    StartupParts, StartupProject, StartupSessions, StartupSettings, StartupWorkflows, SuspendedPlaceholder,
    recap_from,
};
pub use prepare::{PrepareInput, PrepareRefusal, PreparedSpawn, StartupResume, prepare_agent_spawn};
pub use resume_suspended::{
    MessagesOwed, OwedPromptReplay, RemoteRejoin, ResumeSuspendedOptions, resume_suspended_sessions,
};
