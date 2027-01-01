//! `agent-spawn.ts`: starts the agent of a task in its column, with the column's automations around it.

mod app;
mod auto;
mod engine;
mod handoff;
mod lane;
mod opening;
mod run;
mod spawn;

pub use app::{AppStarts, FinalReplies, StartGit};
pub use auto::{
    AutoSpawnOptions, AutoSpawns, EarlyLauncher, ResumeControllers, resolve_init_script_mode,
    setup_still_running_for,
};
pub use engine::{
    OpenBoard, ProjectEngine, ProjectEngines, ProjectVerifiers, RowOptions, RowRunner, StartApps,
    StartServices,
};
pub use lane::{ResolvedSpawn, resolve_spawn_overrides, setup_still_running_note};
pub use run::QUEUED_WITH_THE_AGENT;
pub use spawn::{AgentSpawns, CommitReads, SettingsLane, SpawnRequest};
