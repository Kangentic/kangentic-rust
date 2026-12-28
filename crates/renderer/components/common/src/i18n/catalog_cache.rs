//! What was built from translated text, kept until the language changes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use kangentic_i18n::language_changes;

/// `cachePerCatalogBy`: one value for each key, built when it is first asked for in a language. Keep it in
/// a component's `use_hook`.
pub struct CachePerCatalogBy<Value> {
    build: Box<dyn Fn(&str) -> Value>,
    built: RefCell<HashMap<String, Value>>,
    /// The language changes there were when `built` was started.
    built_at: Cell<u32>,
}

impl<Value: Clone> CachePerCatalogBy<Value> {
    pub fn new(build: impl Fn(&str) -> Value + 'static) -> Self {
        Self {
            build: Box::new(build),
            built: RefCell::default(),
            built_at: Cell::new(language_changes()),
        }
    }

    pub fn get(&self, key: &str) -> Value {
        if self.built_at.replace(language_changes()) != language_changes() {
            self.built.borrow_mut().clear();
        }
        let kept = self.built.borrow().get(key).cloned();
        kept.unwrap_or_else(|| {
            let value = (self.build)(key);
            self.built
                .borrow_mut()
                .insert(key.to_owned(), value.clone());
            value
        })
    }
}

/// `cachePerCatalog`: the same for a value with no key.
pub struct CachePerCatalog<Value>(CachePerCatalogBy<Value>);

impl<Value: Clone> CachePerCatalog<Value> {
    pub fn new(build: impl Fn() -> Value + 'static) -> Self {
        Self(CachePerCatalogBy::new(move |_| build()))
    }

    pub fn get(&self) -> Value {
        self.0.get("")
    }
}
