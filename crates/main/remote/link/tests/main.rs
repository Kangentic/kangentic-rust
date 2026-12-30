//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod disk;
mod helper_files;
mod helper_script;
mod home_files;
mod host_command;
mod host_program;
mod joined;
mod link_errors;
mod link_script;
mod protocol;
mod real_ssh;
mod resume_endpoint;
mod ssh;
mod support;
