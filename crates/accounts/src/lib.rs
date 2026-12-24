//! The logins an agent can run as, and the sessions that start with the app.
//!
//! - [`identity`] says which row of the list a login belongs to, and [`order`] which account runs next.
//! - [`env`](mod@env), [`key_file`] and [`move_notice`] are what a session gets from its account.
//! - [`task_switch`] moves one running task to the account an agent asked for.
//! - [`listed_agents`] and [`config_changed`] keep the settings page in step.
//! - [`startup`] starts the sessions of a project that opens.
//!
//! The original keeps some of these once for the whole app, in a variable of the module. Here the app makes
//! one and hands it to every caller, and `None` stands for a part that is not there yet.

pub mod config_changed;
pub mod env;
pub mod identity;
pub mod key_file;
pub mod listed_agents;
pub mod move_notice;
pub mod order;
pub mod startup;
pub mod task_switch;
