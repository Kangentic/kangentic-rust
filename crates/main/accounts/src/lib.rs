//! The logins an agent can run as, and the sessions that start with the app.
//!
//! - [`identity`] says which row of the list a login belongs to, and [`order`] which account runs next.
//! - [`env`](mod@env), [`key_file`] and [`move_notice`] are what a session gets from its account.
//! - [`folder`] makes the home an account's CLI uses, and [`home_record`] keeps what it was made from.
//!   [`inherited_home`] sorts out the homes the app was started with.
//! - [`task_switch`] moves one running task to the account an agent asked for.
//! - [`session_move`] moves every running session of an agent, [`order_follow`] asks for that when the first
//!   account changes, and [`continuation`] when a session meets its limit.
//! - [`login`] runs a sign-in in a terminal, [`login_watch`] watches for one made elsewhere, and [`usage`] reads
//!   the usage of every account.
//! - [`service`] holds the list of accounts itself, and says which one a session starts on. [`background_stop`]
//!   stops a session a CLI keeps in the background of an account, and [`accounts`] is what a start asks of both.
//! - [`listed_agents`] and [`config_changed`] keep the settings page in step.
//! - [`error`] is why any of it failed. [`report`] says what goes to the developers when an account does not work.
//! - [`startup`] starts the sessions of a project that opens.
//!
//! The original keeps some of these once for the whole app, in a variable of the module. Here the app makes
//! one and hands it to every caller, and `None` stands for a part that is not there yet.

pub mod accounts;
mod background;
pub mod background_stop;
pub mod config_changed;
pub mod continuation;
pub mod env;
pub mod error;
pub mod folder;
pub mod home_record;
pub mod identity;
pub mod inherited_home;
mod json;
pub mod key_file;
pub mod listed_agents;
pub mod login;
pub mod login_watch;
pub mod move_notice;
pub mod order;
pub mod order_follow;
pub mod report;
pub mod service;
pub mod session_move;
pub mod startup;
pub mod task_switch;
pub mod usage;
mod words;
