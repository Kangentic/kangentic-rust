//! How a window closes when something outside it asks: the way its own close button does, unsaved work and all.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

type Closer = Rc<dyn Fn()>;

/// A clone is the same one.
#[derive(Clone, Default)]
pub struct WindowClosers(Rc<RefCell<HashMap<String, Closer>>>);

impl WindowClosers {
    /// `registerWindowCloser`
    pub fn register(&self, window_id: &str, close_with_guard: impl Fn() + 'static) {
        self.0
            .borrow_mut()
            .insert(window_id.to_owned(), Rc::new(close_with_guard));
    }

    /// `unregisterWindowCloser`
    pub fn unregister(&self, window_id: &str) {
        self.0.borrow_mut().remove(window_id);
    }

    /// `requestWindowClose`
    pub fn request_close(&self, window_id: &str) {
        let close = self.0.borrow().get(window_id).cloned();
        if let Some(close) = close {
            close();
        }
    }
}
