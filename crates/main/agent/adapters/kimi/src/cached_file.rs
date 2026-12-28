//! A file's meaning, kept for as long as the file keeps its size and its time.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::files::Files;

use crate::lock;

struct Cached<Value> {
    size: u64,
    modified_ns: i128,
    value: Arc<Value>,
}

/// `cachedFileReader(parse, empty)`
pub(crate) struct CachedFiles<Value> {
    parse: fn(&str) -> Value,
    by_path: Mutex<HashMap<String, Cached<Value>>>,
}

impl<Value: Default> CachedFiles<Value> {
    pub(crate) fn new(parse: fn(&str) -> Value) -> Self {
        Self {
            parse,
            by_path: Mutex::default(),
        }
    }

    /// The file's value, or an empty one when it cannot be read.
    pub(crate) fn read(&self, files: &dyn Files, path: &str) -> Arc<Value> {
        self.try_read(files, path).unwrap_or_else(|_| {
            lock(&self.by_path).remove(path);
            Arc::default()
        })
    }

    fn try_read(&self, files: &dyn Files, path: &str) -> io::Result<Arc<Value>> {
        let stat = files.stat(path)?;
        let is_same = |cached: &&Cached<Value>| {
            cached.size == stat.size && cached.modified_ns == stat.modified_ns
        };
        if let Some(cached) = lock(&self.by_path).get(path).filter(is_same) {
            return Ok(Arc::clone(&cached.value));
        }
        let value = Arc::new((self.parse)(&files.read_text(path)?));
        let cached = Cached {
            size: stat.size,
            modified_ns: stat.modified_ns,
            value: Arc::clone(&value),
        };
        lock(&self.by_path).insert(path.to_owned(), cached);
        Ok(value)
    }
}
