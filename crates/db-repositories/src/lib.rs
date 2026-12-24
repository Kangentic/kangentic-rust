//! Every read and write of the global database and a project's database: `src/main/db/repositories/` of the
//! original.
//!
//! Each repository borrows an open connection and the [`Stamps`](kangentic_database::Stamps) that give new rows
//! their time and id. It holds nothing else, so make one where it is needed.
//!
//! - **A project's repositories** take the project's `&Connection`. The global database's take a
//!   [`GlobalDatabase`], because the dev port ledger has to answer even when that database does not open.
//! - **[`RepositoryError`]** has the original's texts. [`RepositoryError::Refused`] is its `RefusalError`.
//! - **What another part of the app does** is a trait in this crate: [`FailureLog`], [`ProjectRoots`].

mod error;
mod js;
mod outside;
mod sql;

mod actions;
mod background_calls;
mod design_agent_usage;
mod design_guide_deliveries;
mod dev_ports;
mod handoffs;
mod project_groups;
mod projects;
mod remote_command_terminals;
mod ssh_hosts;
mod task_links;

pub use actions::ActionRepository;
pub use background_calls::{
    BackgroundCallGroupRow, BackgroundCallRepository, RecordBackgroundCallInput, TaskBackgroundCallRow,
};
pub use design_agent_usage::{DesignAgentUsageRepository, DesignAgentUsageRow, RecordDesignAgentUsageInput};
pub use design_guide_deliveries::{DesignGuideDeliveryRepository, GUIDE_DELIVERY_KEPT_MS, design_guide_key};
pub use dev_ports::{DevPortListener, DevPortListeners, DevPortRepository};
pub use error::RepositoryError;
pub use handoffs::{HandoffInput, HandoffRepository};
pub use outside::{FailureLog, GlobalDatabase, ProjectRoots, SoftAccess};
pub use project_groups::ProjectGroupRepository;
pub use projects::ProjectRepository;
pub use remote_command_terminals::{RemoteCommandTerminalRecord, RemoteCommandTerminalRepository};
pub use ssh_hosts::SshHostRepository;
pub use task_links::{TaskLinkInput, TaskLinkRepository};
