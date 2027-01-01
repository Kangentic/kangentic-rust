//! Which Browser pane the back and forward keys and mouse buttons go to.

use std::rc::Rc;

use crate::registration::{Registration, Registry};

/// A Browser pane on the screen.
pub trait BrowserNavigationTarget {
    /// Whether the pane is the one the user works in.
    fn is_active(&self) -> bool;
    /// The pane's guest page, or `None` before it has one.
    fn web_contents_id(&self) -> Option<i64>;
    fn can_go_back(&self) -> bool;
    fn can_go_forward(&self) -> bool;
    fn go_back(&self);
    fn go_forward(&self);
}

/// The Browser panes on the screen, in the order they came.
#[derive(Clone, Default)]
pub struct BrowserNavigationTargets {
    panes: Registry<Rc<dyn BrowserNavigationTarget>>,
}

impl BrowserNavigationTargets {
    pub fn register(&self, target: Rc<dyn BrowserNavigationTarget>) -> Registration {
        self.panes.register(target)
    }

    fn find(
        &self,
        wanted: impl Fn(&dyn BrowserNavigationTarget) -> bool,
    ) -> Option<Rc<dyn BrowserNavigationTarget>> {
        let mut panes = self.panes.all().into_iter().map(|(_, pane)| pane);
        panes.find(|pane| wanted(pane.as_ref()))
    }

    /// The first pane that is active.
    #[must_use]
    pub fn resolve(&self) -> Option<Rc<dyn BrowserNavigationTarget>> {
        self.find(|pane| pane.is_active())
    }

    /// The pane that holds this guest page, else an active pane whose guest is not known yet.
    #[must_use]
    pub fn resolve_for_guest(
        &self,
        web_contents_id: i64,
    ) -> Option<Rc<dyn BrowserNavigationTarget>> {
        self.find(|pane| pane.web_contents_id() == Some(web_contents_id))
            .or_else(|| self.find(|pane| pane.web_contents_id().is_none() && pane.is_active()))
    }
}
