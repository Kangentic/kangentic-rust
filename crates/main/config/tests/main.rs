//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod databases;
mod login_manager_on_linux;
mod stay_awake_on_linux;
