//! What these screens need of the rest of the app. Whoever starts a window gives one [`KnowledgeGraphApp`] to its
//! components. A test gives fakes.

use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_helpers_text::terminal_webgl::WebglAttachments;
use kangentic_ui_stores::config::Configs;

/// The parts of a [`KnowledgeGraphApp`].
pub struct KnowledgeGraphParts {
    pub configs: Configs,
    /// The one that the terminals of this window count with too.
    pub webgl: WebglAttachments,
}

/// The app, as the code of these screens sees it. A clone is the same one.
#[derive(Clone)]
pub struct KnowledgeGraphApp(Rc<KnowledgeGraphParts>);

impl KnowledgeGraphApp {
    #[must_use]
    pub fn new(parts: KnowledgeGraphParts) -> Self {
        Self(Rc::new(parts))
    }
}

impl PartialEq for KnowledgeGraphApp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for KnowledgeGraphApp {
    type Target = KnowledgeGraphParts;

    fn deref(&self) -> &KnowledgeGraphParts {
        &self.0
    }
}

/// Gives the app to every component below.
pub fn use_knowledge_graph_app_provider(app: impl FnOnce() -> KnowledgeGraphApp) -> KnowledgeGraphApp {
    use_context_provider(app)
}

#[must_use]
pub fn use_knowledge_graph_app() -> KnowledgeGraphApp {
    use_context::<KnowledgeGraphApp>()
}
