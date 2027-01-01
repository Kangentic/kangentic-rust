//! The logins an agent can run as.
//!
//! - [`login::identity`] says which row of the list a login belongs to, and [`moves::order`] which account runs next.
//! - [`homes::env`], [`homes::key_file`] and [`moves::move_notice`] are what a session gets from its account.
//! - [`homes::folder`] makes the home an account's CLI uses, and [`homes::home_record`] keeps what it was made from.
//!   [`homes::inherited_home`] sorts out the homes the app was started with.
//! - [`moves::task_switch`] moves one running task to the account an agent asked for.
//! - [`moves::session_move`] moves every running session of an agent, [`moves::order_follow`] asks for that when the first
//!   account changes, and [`moves::continuation`] when a session meets its limit.
//! - [`login`] runs a sign-in in a terminal, [`login::login_watch`] watches for one made elsewhere, and [`usage`] reads
//!   the usage of every account.
//! - [`service`] holds the list of accounts itself, and says which one a session starts on. [`service::background_stop`]
//!   stops a session a CLI keeps in the background of an account, and [`service::accounts`] is what a start asks of both.
//! - [`service::listed_agents`] and [`service::config_changed`] keep the settings page in step.
//! - [`error`] is why any of it failed. [`report`] says what goes to the developers when an account does not work.
//!
//! The original keeps some of these once for the whole app, in a variable of the module. Here the app makes
//! one and hands it to every caller, and `None` stands for a part that is not there yet.

pub mod error;
pub mod homes;
mod json;
pub mod login;
pub mod moves;
pub mod report;
pub mod service;
pub mod usage;
mod words;
