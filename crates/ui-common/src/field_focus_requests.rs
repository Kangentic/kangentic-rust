//! A field that shall have the focus once it is there.

use indexmap::IndexMap;

/// Which tasks wait for their field, and since when. The caller gives the time in milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldFocusRequests {
    max_wait_ms: f64,
    pending: IndexMap<String, f64>,
}

impl FieldFocusRequests {
    /// A request older than `max_wait_ms` counts no more.
    #[must_use]
    pub fn new(max_wait_ms: f64) -> Self {
        Self {
            max_wait_ms,
            pending: IndexMap::new(),
        }
    }

    pub fn request(&mut self, task_id: &str, now: f64) {
        self.pending.insert(task_id.to_owned(), now);
    }

    #[must_use]
    pub fn has(&self, task_id: &str, now: f64) -> bool {
        let requested_at = self.pending.get(task_id);
        requested_at.is_some_and(|requested_at| now - requested_at <= self.max_wait_ms)
    }

    /// [`has`](Self::has), and the request is done with.
    pub fn take(&mut self, task_id: &str, now: f64) -> bool {
        let is_waiting = self.has(task_id, now);
        self.pending.shift_remove(task_id);
        is_waiting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `tests/unit/field-focus-requests.test.ts`.
    #[test]
    fn a_request_is_taken_once_and_grows_old() {
        let mut requests = FieldFocusRequests::new(100.0);
        assert!(!requests.take("one", 0.0));
        requests.request("one", 0.0);
        assert!(requests.has("one", 100.0));
        assert!(!requests.has("other", 0.0));
        assert!(requests.take("one", 100.0));
        assert!(!requests.take("one", 100.0));
        requests.request("one", 0.0);
        assert!(!requests.has("one", 101.0));
        assert!(!requests.take("one", 101.0));
    }
}
