//! The tools for developers in the core: the inspection server and its lockfile, the lag journal, the stall profiler,
//! the terminal trace, the `kangentic_devtools_*` tools and what fills a preview with made-up data.
//!
//! Only a build with the feature `devtools` has them, as `__KANGENTIC_DEV__` decides in the original. [`Developer`] has the
//! same functions in both builds, so the rest of the core asks it and needs no condition. Without the feature each of
//! them is empty.

#[cfg(feature = "devtools")]
mod census;
#[cfg(feature = "devtools")]
mod context;
#[cfg(feature = "devtools")]
mod here;
#[cfg(feature = "devtools")]
mod inspected;
#[cfg(feature = "devtools")]
mod menus;
#[cfg(feature = "devtools")]
mod page;
#[cfg(feature = "devtools")]
mod previews;
#[cfg(feature = "devtools")]
mod seeds;
#[cfg(feature = "devtools")]
mod sessions;
#[cfg(feature = "devtools")]
mod traces;

#[cfg(not(feature = "devtools"))]
mod nothing;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_app_messages::task_detail_ownership::TaskDetails;

use kangentic_activity_tracking::{DebugSnapshots, SystemClock, TraceFiles, TraceRecorder};
use kangentic_pty_sessions::terminal_trace::TerminalTrace;

use super::artifacts::ArtifactSide;
use super::browsers::BrowserSide;
use super::desk::Desk;
use super::live::LiveAgents;
use super::parts::Sides;
use super::shared::Shared;
use super::starting::Starting;
use super::tools::ToolSide;

#[cfg(feature = "devtools")]
pub use self::here::Developer;
#[cfg(not(feature = "devtools"))]
pub use self::nothing::Developer;

/// The parts of the core that the tools look at. They are the running ones.
#[cfg_attr(
    not(feature = "devtools"),
    expect(dead_code, reason = "only the tools for developers read them")
)]
pub struct DeveloperFrom<'a> {
    pub desk: &'a Rc<Desk>,
    pub shared: &'a Shared,
    pub starting: &'a Starting,
    pub sides: &'a Sides<'a>,
    /// Only with agents, so only in the test container.
    pub live: Option<&'a LiveAgents>,
    pub artifacts: &'a ArtifactSide,
    pub browsers: &'a BrowserSide,
    pub details: &'a Rc<TaskDetails>,
    pub tools: &'a ToolSide,
}

/// What the sessions write down for developers.
pub struct TracesOfSessions {
    pub trace: Rc<TerminalTrace>,
    pub recorder: Rc<TraceRecorder>,
    pub snapshots: Option<Rc<dyn DebugSnapshots>>,
}

/// The recorder writes only in a build for developers.
struct NoTraces;

impl TraceFiles for NoTraces {
    fn append_with_rotation(&self, _: &Path, _: String, _: u64) {}
    fn reset_rotation(&self, _: &Path) {}
    fn delete(&self, _: &Path) {}
}

impl TracesOfSessions {
    /// Nothing is written down.
    fn none() -> Self {
        Self {
            trace: Rc::new(TerminalTrace::new(false)),
            recorder: Rc::new(TraceRecorder::new(
                Rc::new(SystemClock::default()),
                Rc::new(NoTraces),
                false,
            )),
            snapshots: None,
        }
    }
}

/// Starts of a program, which a build for developers times.
pub type StartsPrograms = Arc<dyn kangentic_agent_common::process::Processes>;
