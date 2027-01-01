//! `diff-subscription-registry.ts`: one watch of a folder for all the windows that look at its diff.

use indexmap::IndexMap;

use crate::diff::diff_watcher::Teardown;

struct PathSubscription {
    teardown: Teardown,
    /// How often each window asked.
    refs_by_sender: IndexMap<u64, usize>,
}

/// `DiffSubscriptionRegistry`
pub struct DiffSubscriptionRegistry {
    entries: IndexMap<String, PathSubscription>,
    subscribe_to_path: Box<dyn Fn(&str) -> Teardown + Send>,
    on_path_released: Box<dyn Fn(&str) + Send>,
}

impl DiffSubscriptionRegistry {
    /// `new DiffSubscriptionRegistry(subscribeToPath, onPathReleased)`. The teardown of a path runs before
    /// `on_path_released` hears of it.
    #[must_use]
    pub fn new(
        subscribe_to_path: impl Fn(&str) -> Teardown + Send + 'static,
        on_path_released: impl Fn(&str) + Send + 'static,
    ) -> Self {
        Self {
            entries: IndexMap::new(),
            subscribe_to_path: Box::new(subscribe_to_path),
            on_path_released: Box::new(on_path_released),
        }
    }

    /// `subscribe(senderId, worktreePath)`
    pub fn subscribe(&mut self, sender: u64, worktree_path: &str) {
        let entry = self
            .entries
            .entry(worktree_path.to_owned())
            .or_insert_with(|| PathSubscription {
                teardown: (self.subscribe_to_path)(worktree_path),
                refs_by_sender: IndexMap::new(),
            });
        *entry.refs_by_sender.entry(sender).or_default() += 1;
    }

    /// `unsubscribe(senderId, worktreePath)`
    pub fn unsubscribe(&mut self, sender: u64, worktree_path: &str) {
        let Some(entry) = self.entries.get_mut(worktree_path) else {
            return;
        };
        let Some(refs) = entry.refs_by_sender.get_mut(&sender) else {
            return;
        };
        if *refs > 1 {
            *refs -= 1;
            return;
        }
        entry.refs_by_sender.shift_remove(&sender);
        if entry.refs_by_sender.is_empty() {
            self.release_path(worktree_path);
        }
    }

    /// `releaseSender(senderId)`: a window is gone.
    pub fn release_sender(&mut self, sender: u64) {
        let paths: Vec<String> = self.entries.keys().cloned().collect();
        for path in paths {
            let is_released = self.entries.get_mut(&path).is_some_and(|entry| {
                entry.refs_by_sender.shift_remove(&sender).is_some()
                    && entry.refs_by_sender.is_empty()
            });
            if is_released {
                self.release_path(&path);
            }
        }
    }

    fn release_path(&mut self, worktree_path: &str) {
        if let Some(entry) = self.entries.shift_remove(worktree_path) {
            (entry.teardown)();
            (self.on_path_released)(worktree_path);
        }
    }
}

/// The cases of `tests/unit/diff-subscription-registry.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const A: &str = "/mock/worktrees/task-a";
    const B: &str = "/mock/worktrees/task-b";

    /// A registry, and a function that gives what it did since the last call.
    fn registry() -> (DiffSubscriptionRegistry, impl Fn() -> Vec<String>) {
        let did: Arc<Mutex<Vec<String>>> = Arc::default();
        let note = {
            let did = Arc::clone(&did);
            move |what: &str, path: &str| did.lock().unwrap().push(format!("{what} {path}"))
        };
        let released = note.clone();
        let subscribe = move |path: &str| {
            note("watch", path);
            let (note, path) = (note.clone(), path.to_owned());
            Box::new(move || note("teardown", &path)) as Teardown
        };
        let registry =
            DiffSubscriptionRegistry::new(subscribe, move |path| released("released", path));
        (registry, move || std::mem::take(&mut *did.lock().unwrap()))
    }

    fn watched(path: &str) -> Vec<String> {
        vec![format!("watch {path}")]
    }

    fn released(path: &str) -> Vec<String> {
        vec![format!("teardown {path}"), format!("released {path}")]
    }

    #[test]
    fn watches_a_path_once_until_the_last_window_leaves() {
        let (mut registry, did) = registry();
        for sender in 1..=3 {
            registry.subscribe(sender, A);
        }
        assert_eq!(did(), watched(A));
        registry.subscribe(1, B);
        assert_eq!(did(), watched(B));
        registry.unsubscribe(1, A);
        registry.unsubscribe(2, A);
        assert_eq!(did(), [""; 0]);
        registry.unsubscribe(3, A);
        assert_eq!(did(), released(A));
        registry.unsubscribe(3, A);
        assert_eq!(did(), [""; 0]);
        registry.subscribe(1, A);
        assert_eq!(did(), watched(A));
    }

    #[test]
    fn counts_how_often_a_window_asked() {
        let (mut registry, did) = registry();
        registry.subscribe(1, A);
        registry.subscribe(1, A);
        registry.unsubscribe(1, A);
        assert_eq!(did(), watched(A));
        registry.unsubscribe(1, A);
        assert_eq!(did(), released(A));
    }

    #[test]
    fn forgets_a_window_and_releases_only_what_nobody_else_watches() {
        let (mut registry, did) = registry();
        for (sender, path) in [(1, A), (1, A), (1, B), (2, A)] {
            registry.subscribe(sender, path);
        }
        did();
        registry.release_sender(1);
        assert_eq!(did(), released(B));
        registry.unsubscribe(2, A);
        assert_eq!(did(), released(A));
    }

    #[test]
    fn ignores_a_path_or_a_window_it_does_not_know() {
        let (mut registry, did) = registry();
        registry.unsubscribe(1, A);
        registry.subscribe(1, A);
        registry.unsubscribe(2, A);
        registry.release_sender(99);
        assert_eq!(did(), watched(A));
    }
}
