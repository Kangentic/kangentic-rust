//! The start, the services after it, and the end.

pub mod app_program;
pub mod awake;
pub mod from_app;
pub mod home_install;
pub mod own_homes;
pub mod passes;
pub mod quit;
pub mod services;
pub mod start;
pub mod system;
#[cfg(windows)]
pub mod system_events;
pub mod update_proof;
pub mod upkeep;
