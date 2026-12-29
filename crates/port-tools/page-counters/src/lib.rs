//! A page of a part, built by `scripts/port-page-tests.mjs`, says here which of its lines ran. An example page takes it
//! with `use kangentic_page_counters as _;`. Without the feature `counters` nothing is in it.

#[cfg(feature = "counters")]
use wasm_bindgen::prelude::wasm_bindgen;

/// The counters since the page was loaded, in the format of `llvm-profdata`. Nothing when they cannot be written.
#[cfg(feature = "counters")]
#[wasm_bindgen(js_name = pageCounters)]
#[must_use]
pub fn page_counters() -> Vec<u8> {
    let mut bytes = Vec::new();
    // SAFETY: it reads the counters while nothing changes them, and a page has one thread.
    let written = unsafe { minicov::capture_coverage(&mut bytes) };
    written.map(|()| bytes).unwrap_or_default()
}
