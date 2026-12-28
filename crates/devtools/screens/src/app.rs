//! What the developer tools need of the page they are in. Whoever starts a window gives one [`DevtoolsApp`] to
//! its components.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::renderer::install::InspectedTerminals;
use crate::renderer::lag_recorder::{LagPage, LagRecorder};
use crate::renderer::state_mirror::{PreviewStores, StateMirror};

/// The parts of a [`DevtoolsApp`].
pub struct DevtoolsParts {
    pub mirror: Rc<StateMirror>,
    pub lag: LagRecorder,
    pub page: Rc<dyn LagPage>,
    pub terminals: Rc<dyn InspectedTerminals>,
}

/// The page, as the developer tools see it. A clone is the same one. What was recorded lives in here, so it
/// outlives the components.
#[derive(Clone)]
pub struct DevtoolsApp(Rc<DevtoolsParts>);

impl DevtoolsApp {
    /// `page` is [`crate::renderer::web::WebPage`], or a fake.
    #[must_use]
    pub fn new(
        stores: PreviewStores,
        terminals: Rc<dyn InspectedTerminals>,
        page: Rc<dyn LagPage>,
    ) -> Self {
        Self(Rc::new(DevtoolsParts {
            mirror: Rc::new(StateMirror::new(stores)),
            lag: LagRecorder::new(Rc::clone(&page)),
            page,
            terminals,
        }))
    }
}

impl PartialEq for DevtoolsApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for DevtoolsApp {
    type Target = DevtoolsParts;

    fn deref(&self) -> &DevtoolsParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_devtools_app_provider(app: impl FnOnce() -> DevtoolsApp) -> DevtoolsApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_devtools_app() -> DevtoolsApp {
    use_context::<DevtoolsApp>()
}
