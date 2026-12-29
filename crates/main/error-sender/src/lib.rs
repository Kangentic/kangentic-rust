//! Sends error reports with the Sentry SDK. It is the only code of the app that does.
//!
//! [`Sender`] is the [`ErrorSink`](kangentic_analytics::analytics::error_reporting::ErrorSink) of a build that was given an address.
//! `analytics` decides what a report may say. This crate makes the event of it, counts the ones that repeat, and brings it to the server.
//!
//! A report comes in one of three ways:
//!
//! - a failure that was caught: [`ErrorSink::capture`](kangentic_analytics::analytics::error_reporting::ErrorSink::capture),
//! - a [`Record`](kangentic_crash_reports::Record) that a program left in the spool when it failed: [`Sender::look_at_records`],
//! - something the core saw end or fail, such as a page: [`Sender::report`].
//!
//! Each goes to one thread, which starts with the first of them. There `before_send` takes out what is the user's, after `words` left only the app's own, `flood` holds back
//! what came before, and `post` sends the rest. Each is on the disk until the server has taken it (`unsent`).

mod courier;
mod events;
mod flood;
mod post;
mod sender;
mod stack;
mod unsent;
mod words;

pub use events::{GonePage, PageError, PageFailure, Seen};
pub use sender::{Pace, Sender, SenderError, Setup, System, as_of, check_address};
