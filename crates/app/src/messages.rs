//! What the window itself answers, until `first-app` connects the core. Both programs of this crate use it.

use kangentic_core_link::{Request, Topic};
use serde::{Deserialize, Serialize};

/// Which program this is, and where it keeps its data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskAbout {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub name: String,
    pub version: String,
    pub data_folder: String,
}

impl Request for AskAbout {
    const NAME: &'static str = "window.about";
    type Answer = About;
}

/// Whether the window is the one in front.
pub struct InFront;

impl Topic for InFront {
    const NAME: &'static str = "window.inFront";
    type State = bool;
    type Change = bool;
}
