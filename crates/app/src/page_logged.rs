//! The one message of the page that `lib.rs` does not take, because the original's tests have no core to log to.

use kangentic_core_link::Request;
use serde::{Deserialize, Serialize};

/// A line that a page wrote to its console, for the core's log. `level` is the browser's word for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLogged {
    pub level: String,
    pub text: String,
}

impl Request for PageLogged {
    const NAME: &'static str = "window.logged";
    type Answer = ();
}
