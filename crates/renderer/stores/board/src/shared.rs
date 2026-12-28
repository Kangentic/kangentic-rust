//! A value many places hold and nobody changes in place, as every value in the original's stores is.

use std::fmt;
use std::hash::Hash;
use std::ops::Deref;
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A value that is equal only to itself, as an object is with JavaScript's `===`.
///
/// A clone is the same value and costs nothing. A changed value is a new one, even when it holds the same
/// content. So a screen that compares what it drew last with what it would draw now needs no deep look, and
/// draws again only when the original would.
///
/// ```
/// use kangentic_ui_stores_board::Shared;
///
/// let first = Shared::new(vec![1, 2]);
/// assert!(first == first.clone());
/// assert!(first != Shared::new(vec![1, 2]));
/// ```
pub struct Shared<T>(Arc<T>);

impl<T> Shared<T> {
    #[must_use]
    pub fn new(value: T) -> Self {
        Self(Arc::new(value))
    }

    /// A copy with a change made to it. The result is a new value whatever the change does.
    #[must_use]
    pub fn with(&self, change: impl FnOnce(&mut T)) -> Self
    where
        T: Clone,
    {
        let mut value = T::clone(&self.0);
        change(&mut value);
        Self::new(value)
    }

    /// Puts a changed copy in this place.
    pub fn change(&mut self, change: impl FnOnce(&mut T))
    where
        T: Clone,
    {
        *self = self.with(change);
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Eq for Shared<T> {}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> From<T> for Shared<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<T: Serialize> Serialize for Shared<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Shared<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::new)
    }
}

/// A list of rows, such as tasks. A row that did not change stays the same row in the next list.
pub type Rows<T> = Shared<Vec<Shared<T>>>;

/// Values by the id of a task, a session or a pane, in the order they came.
pub type ById<T> = Shared<IndexMap<String, T>>;

/// The ids something holds for.
pub type Ids = Shared<IndexSet<String>>;

/// The rows as the main process sent them.
pub fn rows<T>(items: Vec<T>) -> Vec<Shared<T>> {
    items.into_iter().map(Shared::new).collect()
}

/// Puts a value in the place of this id.
pub fn put<T: Clone>(map: &mut ById<T>, id: &str, value: T) {
    map.change(|map| {
        map.insert(id.to_owned(), value);
    });
}

/// Takes an id out. Without it, the map stays the same map.
pub fn take_out<T: Clone>(map: &mut ById<T>, id: &str) {
    if map.contains_key(id) {
        map.change(|map| {
            map.shift_remove(id);
        });
    }
}

/// Takes a value out of a set, or puts it in when it is not there.
pub fn toggle<T: Clone + Eq + Hash>(set: &mut Shared<IndexSet<T>>, value: T) {
    set.change(|set| {
        if !set.shift_remove(&value) {
            set.insert(value);
        }
    });
}
