//! What held the app up, kept past a restart.
//!
//! The monitor of `kangentic-diagnostics` measures. Here [`stall_profiler`] looks at each long delay,
//! [`journal`] writes everything to one file per launch, [`reader`] reads those files, [`host`] connects them
//! to the running app, and [`budget`] says whether the developer tools themselves are cheap enough.

pub mod budget;
pub mod cpu_profile;
pub mod host;
pub mod journal;
pub mod reader;
pub mod stall_profiler;
