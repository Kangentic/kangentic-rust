//! New ids.

use crate::window::Window;

/// Makes ids, besides what [`Window`] does.
pub trait IdWindow: Window {
    /// `crypto.randomUUID()`
    fn new_id(&self) -> String;
}
