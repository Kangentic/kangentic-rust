//! What `scripts/port-spec/programs.mjs` hands over, because it is JavaScript or stands in files that npm reads.
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::Value;

use crate::steps::from_script;

#[derive(Deserialize)]
pub struct Parts {
    /// A function that gives a page of the port its window. It takes the port of `kangentic-box-window`.
    pub window: String,
    /// The script that puts `window.electronAPI` in front of the port's core.
    pub bridge: String,
    /// Where the page of the port is served. The original brings its own.
    pub server: Option<String>,
    /// The version that each program says it is, by `original` and `port`.
    pub versions: Value,
}

pub fn parts() -> &'static Parts {
    static PARTS: OnceLock<Parts> = OnceLock::new();
    PARTS.get_or_init(|| {
        let text = std::fs::read_to_string(from_script("PORT_SPEC_PAGE_PARTS"));
        serde_json::from_str(&text.expect("the parts are there")).expect("they are JSON")
    })
}
