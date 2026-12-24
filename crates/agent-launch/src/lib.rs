//! What every agent adapter shares around a launch: the prompts, the conversation files, the launch options
//! and the owner's approval of a plan.
//!
//! - [`prompt`] writes what an agent is told: the task, its workflow, a handoff, a recap of a lost conversation.
//! - [`conversation`] reads what an agent wrote: the message trail, the tail of a transcript, a page of it.
//! - [`terminal`] reads what an agent shows: its status records, its status bar, its first screens and last lines.
//! - [`launch`] settles how an agent starts, and [`hooks`] what an adapter puts into its CLI's settings.
//! - [`folders`], [`git_exclude`] and [`disk`] are the files an agent keeps by a folder. [`accounts`] are its logins.
//! - [`answer`] reads what an agent answers to one question of the app, and [`terminal_namer`] asks for a name.
//! - [`plan_approval`] and [`running_work`] stand in for the owner, or ask the owner.
//! - [`board_prompts`] and [`issue_links`] are what a user adds to a board and a task.
//!
//! A fact of one agent comes in as a small struct or a closure, never as the adapter itself, which a later
//! crate owns. Where the original keeps a value for the whole app, such as [`launch::SummarizeSlots`], the app
//! makes one and hands it to every caller.
//!
//! `isPlainRecord` of `plain-record.ts` is `serde_json::Value::as_object` here. `sqlite-loader.ts` finds the
//! database library of Node, which `rusqlite` is here, and `index.ts` only names the other files.

mod js;

pub mod accounts;
pub mod answer;
pub mod board_prompts;
pub mod bounded;
pub mod conversation;
pub mod css;
pub mod disk;
pub mod folders;
pub mod git_exclude;
pub mod hooks;
pub mod issue_links;
pub mod launch;
pub mod plan_approval;
pub mod prompt;
pub mod running_work;
pub mod terminal;
pub mod terminal_namer;
pub mod text;
