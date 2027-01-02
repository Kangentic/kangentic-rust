//! What a project looked like when the person left it, so that going back shows it at once:
//! `project-cache.ts`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use kangentic_shared_types::{
    AppConfig, BacklogTask, BoardConfigGetShortcutsResultItem, BoardProfile, ColumnAutomation,
    Number, Swimlane, Task,
};

use indexmap::IndexMap;

use crate::{Rows, Shared};

/// The board of a project. Its rows are the ones the board had, so a card that comes back is the same card.
#[derive(Debug, Clone, Default)]
pub struct BoardSnapshot {
    pub tasks: Rows<Task>,
    pub swimlanes: Rows<Swimlane>,
    pub archived_tasks: Rows<Task>,
    pub archived_total_count: Number,
    pub older_label_counts: Shared<Vec<(String, Number)>>,
    pub older_count_by_board: Shared<IndexMap<String, Number>>,
    pub archived_fully_loaded: bool,
    pub shortcuts: Shared<Vec<BoardConfigGetShortcutsResultItem>>,
    pub automations: Shared<Vec<ColumnAutomation>>,
    pub board_profiles: Shared<Vec<BoardProfile>>,
}

/// Everything a project's screens showed.
#[derive(Debug, Clone)]
pub struct ProjectSnapshot {
    pub board: BoardSnapshot,
    pub backlog: Rows<BacklogTask>,
    pub config: Shared<AppConfig>,
    /// The task whose window was open.
    pub detail_task_id: Option<String>,
}

#[derive(Default)]
struct Projects {
    snapshots: HashMap<String, Rc<ProjectSnapshot>>,
    seen: HashSet<String>,
    dirty: HashSet<String>,
}

/// The projects the window has shown. A clone is the same cache.
#[derive(Clone, Default)]
pub struct ProjectCache(Rc<RefCell<Projects>>);

impl ProjectCache {
    /// Whether the snapshot can be shown as it is: the project was loaded once, and nothing changed since.
    #[must_use]
    pub fn is_warm(&self, project_id: &str) -> bool {
        let projects = self.0.borrow();
        projects.seen.contains(project_id)
            && !projects.dirty.contains(project_id)
            && projects.snapshots.contains_key(project_id)
    }

    /// The project is loaded, so what it shows is right.
    pub fn mark_seen(&self, project_id: &str) {
        let mut projects = self.0.borrow_mut();
        projects.seen.insert(project_id.to_owned());
        projects.dirty.remove(project_id);
    }

    pub fn save(&self, project_id: &str, snapshot: ProjectSnapshot) {
        self.0
            .borrow_mut()
            .snapshots
            .insert(project_id.to_owned(), Rc::new(snapshot));
    }

    /// The snapshot, whether or not it is out of date. Ask [`Self::is_warm`] first.
    #[must_use]
    pub fn snapshot(&self, project_id: &str) -> Option<Rc<ProjectSnapshot>> {
        self.0.borrow().snapshots.get(project_id).cloned()
    }

    /// Something in the project changed while another one was open.
    pub fn invalidate(&self, project_id: &str) {
        self.0.borrow_mut().dirty.insert(project_id.to_owned());
    }

    pub fn invalidate_all(&self) {
        let mut projects = self.0.borrow_mut();
        let seen = projects.seen.clone();
        projects.dirty.extend(seen);
    }

    /// The project was deleted.
    pub fn forget(&self, project_id: &str) {
        let mut projects = self.0.borrow_mut();
        projects.snapshots.remove(project_id);
        projects.seen.remove(project_id);
        projects.dirty.remove(project_id);
    }
}
