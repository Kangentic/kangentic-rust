//! How the rail makes the panel wider when its edge is pushed on.

use std::rc::Rc;

use dioxus::prelude::*;

/// One drag that changes the width of the panel.
pub trait PanelWidthSession {
    /// Asks for this many pixels more than at the start, and gives back how many it got.
    fn resize(&self, delta: f64) -> f64;
    /// Keeps the width.
    fn commit(&self);
    /// Goes back to the width at the start.
    fn cancel(&self);
}

/// What the panel offers to what is in it.
pub trait PanelWidthChange {
    /// `None` when the panel cannot change its width now. With `spill_left` it also grows to the left, once its
    /// right side has no more room.
    fn begin(&self, spill_left: bool) -> Option<Rc<dyn PanelWidthSession>>;
}

/// [`PanelWidthChange`] as a context.
#[derive(Clone)]
pub struct PanelWidth(pub Rc<dyn PanelWidthChange>);

/// The panel around this component. The window of the detached panel has none.
#[must_use]
pub fn use_panel_width_change() -> Option<PanelWidth> {
    use_hook(try_consume_context::<PanelWidth>)
}
