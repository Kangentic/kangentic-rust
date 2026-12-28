//! `task-detail-ownership.ts`: the one place that says in which window the detail of a task opens.
//!
//! A page reports every detail it shows, each time. What it does not report, it does not have.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;

use kangentic_shared_types::{Number, TaskDetailDestination, TaskDetailHost, TaskDetailOwner, ipc};
use kangentic_task_detail::{DetailOwnerRegistry, OwnedDetail, RegistrySnapshot};
use serde_json::{Value, json};

/// The pages of the app, by the number each has, and the windows they are in.
pub trait DetailPages {
    /// The pages of all windows that are open.
    fn open(&self) -> Vec<Number>;

    /// Tells a page something. One that is gone hears nothing.
    fn send(&self, page: Number, channel: &str, values: &[Value]);

    /// Whether the page is there, and so is its window.
    fn has_window(&self, page: Number) -> bool;

    /// `previewStaysInBackground`, which only a development build asks: the app may not come forward.
    fn stays_in_background(&self) -> bool;

    /// Whether the page's window is minimized.
    fn is_minimized(&self, page: Number) -> bool;

    fn restore(&self, page: Number);

    fn focus(&self, page: Number);
}

/// What became of a page. The app hands on what it hears of each of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageEvent {
    /// `did-start-navigation`
    Navigates {
        is_main_frame: bool,
        is_same_document: bool,
    },
    /// `render-process-gone`
    Crashed,
    /// `destroyed`
    Closed,
}

/// `registerTaskDetailOwnershipHandlers`
pub struct TaskDetails {
    pages: Rc<dyn DetailPages>,
    owners: RefCell<DetailOwnerRegistry>,
    /// The pages that reported something.
    reporting: RefCell<HashSet<u64>>,
}

impl TaskDetails {
    #[must_use]
    pub fn new(pages: Rc<dyn DetailPages>, owners: DetailOwnerRegistry) -> Self {
        Self {
            pages,
            owners: RefCell::new(owners),
            reporting: RefCell::default(),
        }
    }

    /// `detailOwnerRegistry.ownerOf`: who shows the detail of this task.
    #[must_use]
    pub fn owner_of(&self, project_id: &str, task_id: &str) -> Option<TaskDetailOwner> {
        let detail = OwnedDetail::new(project_id, task_id);
        self.owners.borrow().owner_of(&detail)
    }

    /// `detailOwnerRegistry.snapshot()`, for the tools for developers.
    #[must_use]
    pub fn snapshot(&self) -> RegistrySnapshot {
        self.owners.borrow().snapshot()
    }

    /// `DETAIL_REQUEST_OPEN`: where the detail opens. The page it opens in is told so, after the page that has it now
    /// was told to close it.
    pub fn request_open(
        &self,
        page: Number,
        project_id: &str,
        task_id: &str,
        host: TaskDetailHost,
    ) -> TaskDetailDestination {
        let requester = TaskDetailOwner {
            web_contents_id: page,
            host,
        };
        let detail = OwnedDetail::new(project_id, task_id);
        let destination = self.owners.borrow_mut().resolve_open(&detail, requester);
        match destination {
            TaskDetailDestination::FocusedExisting { owner } => self.raise(owner.web_contents_id),
            TaskDetailDestination::OpenHere {
                owner,
                closed_elsewhere,
            } => {
                self.raise(owner.web_contents_id);
                if let Some(previous) = closed_elsewhere {
                    self.tell(previous, ipc::DETAIL_CLOSE_HERE, &detail);
                }
                self.tell(owner, ipc::DETAIL_OPEN_HERE, &detail);
            }
        }
        destination
    }

    /// `DETAIL_SYNC_OWNED`: every detail that a page shows in this place.
    pub fn sync_owned(&self, page: Number, host: TaskDetailHost, entries: &[OwnedDetail]) {
        let reporter = TaskDetailOwner {
            web_contents_id: page,
            host,
        };
        let result = self.owners.borrow_mut().sync_owned(reporter, entries);
        for taken in &result.displaced {
            self.tell(taken.previous, ipc::DETAIL_CLOSE_HERE, &taken.detail);
        }
        // A page reports while a window is dragged too, many times a second.
        if !result.added.is_empty() || !result.removed.is_empty() {
            self.publish();
        }
        self.reporting.borrow_mut().insert(page.get().to_bits());
    }

    /// A page that goes, or that loads again, shows nothing any more. The original listens to each page from its
    /// first report on, and a second time when it reports after a crash. Then it says the same thing twice.
    pub fn page_event(&self, page: Number, event: PageEvent) {
        let key = page.get().to_bits();
        let is_reporting = match event {
            // A link within the page, or a frame in it.
            PageEvent::Navigates {
                is_main_frame,
                is_same_document,
            } if !is_main_frame || is_same_document => false,
            PageEvent::Navigates { .. } | PageEvent::Crashed => {
                self.reporting.borrow().contains(&key)
            }
            PageEvent::Closed => self.reporting.borrow_mut().remove(&key),
        };
        if is_reporting {
            self.owners.borrow_mut().release_all_for(page);
            self.publish();
        }
    }

    /// `focusWindowOf`
    fn raise(&self, page: Number) {
        if !self.pages.has_window(page) || self.pages.stays_in_background() {
            return;
        }
        if self.pages.is_minimized(page) {
            self.pages.restore(page);
        }
        self.pages.focus(page);
    }

    fn tell(&self, owner: TaskDetailOwner, channel: &str, detail: &OwnedDetail) {
        let values = [
            json!(detail.project_id),
            json!(detail.task_id),
            json!(owner.host),
        ];
        self.pages.send(owner.web_contents_id, channel, &values);
    }

    /// `publishRemoteOwners`: tells each page which details another one shows, so that it shows no terminal of
    /// theirs.
    fn publish(&self) {
        for page in self.pages.open() {
            let elsewhere = self.owners.borrow().owned_elsewhere(page);
            self.pages
                .send(page, ipc::DETAIL_REMOTE_OWNERS, &[json!(elsewhere)]);
        }
    }
}

impl fmt::Debug for TaskDetails {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskDetails")
            .finish_non_exhaustive()
    }
}
