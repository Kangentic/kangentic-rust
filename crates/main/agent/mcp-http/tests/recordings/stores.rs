//! The addresses the desk of `browser-sessions` saves, in memory.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kangentic_browser_sessions::registry::state_files::StateFiles;
use serde_json::Value;

use crate::world::lock;

#[derive(Default)]
pub struct MemoryFiles(Mutex<BTreeMap<PathBuf, String>>);

impl MemoryFiles {
    pub fn with(files: &BTreeMap<String, String>) -> Arc<Self> {
        assert!(files.is_empty(), "a desk starts with none");
        Arc::default()
    }
}

impl StateFiles for MemoryFiles {
    fn read(&self, file: &Path) -> Option<String> {
        lock(&self.0).get(file).cloned()
    }

    fn write_json(&self, file: &Path, value: &Value, _: &'static str) {
        lock(&self.0).insert(file.to_owned(), value.to_string());
    }
}
