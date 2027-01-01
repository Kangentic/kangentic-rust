//! Whether a page that spans projects (Usage, Monitor, Knowledge Graph, Workflows) or another page of the app
//! shows over the board.

use std::rc::Rc;

use kangentic_shared_types::{PopOutDescriptor, PopOutWorkflowsParams};
use kangentic_ui_stores::Store;
use kangentic_ui_stores::announcements::AnnouncementsState;
use kangentic_ui_stores::knowledge_graph::KnowledgeGraphState;
use kangentic_ui_stores::monitor::MonitorState;
use kangentic_ui_stores::pop_out::PopOutState;
use kangentic_ui_stores::updater::UpdaterState;
use kangentic_ui_stores::usage_dashboard::UsageDashboardState;
use kangentic_ui_stores::workflows_page::WorkflowsPageState;

use crate::reactive::use_followed;

/// A page that spans projects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossProjectPage {
    Usage,
    Monitor,
    KnowledgeGraph,
    Workflows,
}

/// The order they are closed in.
const PAGES: [CrossProjectPage; 4] = [
    CrossProjectPage::Usage,
    CrossProjectPage::Monitor,
    CrossProjectPage::KnowledgeGraph,
    CrossProjectPage::Workflows,
];

impl CrossProjectPage {
    fn window(self) -> PopOutDescriptor {
        match self {
            Self::Usage => PopOutDescriptor::Stats {},
            Self::Monitor => PopOutDescriptor::Monitor {},
            Self::KnowledgeGraph => PopOutDescriptor::KnowledgeGraph {},
            Self::Workflows => PopOutDescriptor::Workflows(PopOutWorkflowsParams::default()),
        }
    }
}

/// The stores of the pages. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct AppPages {
    pub usage: Store<UsageDashboardState>,
    pub monitor: Store<MonitorState>,
    pub knowledge_graph: Store<KnowledgeGraphState>,
    pub workflows: Store<WorkflowsPageState>,
    pub announcements: Store<AnnouncementsState>,
    pub updater: Store<UpdaterState>,
    pub pop_outs: Store<PopOutState>,
    /// The `close` of the page's store.
    pub close: Rc<dyn Fn(CrossProjectPage)>,
}

impl AppPages {
    fn is_open(&self, page: CrossProjectPage) -> bool {
        match page {
            CrossProjectPage::Usage => self.usage.get().stats_open,
            CrossProjectPage::Monitor => self.monitor.get().monitor_open,
            CrossProjectPage::KnowledgeGraph => self.knowledge_graph.get().graph_open,
            CrossProjectPage::Workflows => self.workflows.get().page_open,
        }
    }

    /// Whether one of the pages that span projects shows here. One in a window of its own does not count.
    #[must_use]
    pub fn is_cross_project_page_showing(&self) -> bool {
        let pop_outs = self.pop_outs.get();
        PAGES
            .into_iter()
            .any(|page| self.is_open(page) && !pop_outs.is_open(&page.window()))
    }

    /// Closes the pages that are open, and leaves the others alone: a close also ends what its page had begun.
    pub fn close_cross_project_pages(&self) {
        for page in PAGES {
            if self.is_open(page) {
                (self.close)(page);
            }
        }
    }

    /// Whether any page shows over the board, News and Updates too.
    #[must_use]
    pub fn is_app_page_showing(&self) -> bool {
        self.is_cross_project_page_showing()
            || self.announcements.get().page_open
            || self.updater.get().page_open
    }

    fn follow(&self, read: impl Fn(&Self) -> bool + 'static) -> bool {
        let pages = self.clone();
        use_followed(
            |changed| {
                macro_rules! hear {
                    ($($store:ident)+) => {
                        vec![$({
                            let changed = Rc::clone(&changed);
                            self.$store.subscribe(move |_, _| changed())
                        }),+]
                    };
                }
                hear!(usage monitor knowledge_graph workflows announcements updater pop_outs)
            },
            move || read(&pages),
        )
    }
}

/// [`AppPages::is_cross_project_page_showing`], kept up to date.
#[must_use]
pub fn use_cross_project_page_showing(pages: &AppPages) -> bool {
    pages.follow(AppPages::is_cross_project_page_showing)
}

/// [`AppPages::is_app_page_showing`], kept up to date.
#[must_use]
pub fn use_app_page_showing(pages: &AppPages) -> bool {
    pages.follow(AppPages::is_app_page_showing)
}
