//! What happens when the page of a window dies.

use std::sync::Mutex;

use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{HostMemorySample, Number};

use crate::lock;

pub const RENDERER_RELOAD_WINDOW_MS: i64 = 10 * 60_000;
pub const RENDERER_RELOAD_MAX: usize = 3;

/// Lets a page be loaded again [`RENDERER_RELOAD_MAX`] times in [`RENDERER_RELOAD_WINDOW_MS`], so one that
/// dies at every start does not go round for ever.
#[derive(Debug, Default)]
pub struct RendererReloadGate {
    reloads: Mutex<Vec<i64>>,
}

impl RendererReloadGate {
    /// Whether the page may be loaded again at `now`. A yes counts as a reload.
    pub fn try_reload(&self, now: i64) -> bool {
        let mut reloads = lock(&self.reloads);
        reloads.retain(|reload| now - reload < RENDERER_RELOAD_WINDOW_MS);
        if reloads.len() >= RENDERER_RELOAD_MAX {
            return false;
        }
        reloads.push(now);
        true
    }
}

/// Whether loading the page again helps. The reason is Chromium's word for how the process ended.
#[must_use]
pub fn is_recoverable_renderer_death(reason: &str) -> bool {
    matches!(reason, "oom" | "crashed")
}

fn megabytes(bytes: Number) -> String {
    Number::new(js::round(bytes.get() / (1024.0 * 1024.0))).to_string()
}

/// How much memory was left when the page died, in the language of the app. `None` where nothing is known.
#[must_use]
pub fn format_host_memory_detail_line(sample: Option<&HostMemorySample>) -> Option<String> {
    let sample = sample?;
    if let Some(remaining) = sample.commit_remaining_bytes {
        return Some(t!(
            "Free system memory (commit) at the time: {remainingMb} MB.",
            remainingMb = megabytes(remaining)
        ));
    }
    let available = sample.physical_available_bytes?;
    Some(t!(
        "Available system memory at the time: {availableMb} MB.",
        availableMb = megabytes(available)
    ))
}
