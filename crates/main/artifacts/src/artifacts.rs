//! The links and pages a task keeps as its artifacts, and the Design agent that draws them.
//!
//! - [`linking`] adds a link to a task. [`detection`] finds the links in what an agent says or prints, and
//!   [`domain_report`] tells which sites the app does not know yet.
//! - [`view_state`] opens and closes a task's Artifacts view.
//! - [`design_roles`] says who draws a design, and holds what each agent is told about it.
//! - [`design_guide_block`] puts the design guide into a message. [`design_guide_delivery`] sees that a
//!   conversation gets it once, [`design_guide_store`] saves the owner's changes to it, and
//!   [`design_guide_source`] says whether the owner asked for one.
//! - [`design_agent`] starts and ends the Design agent of a task.
//! - [`design_agent_conversation`] remembers the conversation of a task's Design agent, so the next start goes
//!   on in it. [`design_agent_usage`] writes down what its sessions cost, and [`design_agent_record`] answers
//!   for a session after it ended.
//! - [`first_design_agent`] picks the Design agent of a new install.
//!
//! What other parts of the app do for these is in [`outside`].

pub mod design_agent;
pub mod design_agent_conversation;
pub mod design_agent_prompt;
pub mod design_agent_record;
pub mod design_agent_resume_report;
pub mod design_agent_usage;
pub mod design_guide_block;
pub mod design_guide_delivery;
pub mod design_guide_source;
pub mod design_guide_store;
pub mod design_note_id;
pub mod design_roles;
pub mod detection;
pub mod domain_report;
pub mod drawing_folder;
mod error;
pub mod first_design_agent;
pub mod linking;
pub mod outside;
pub mod view_state;

pub use error::ArtifactError;
