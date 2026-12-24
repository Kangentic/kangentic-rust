//! The tasks that wait outside the board, and what is picked and filtered among them: `backlog-store.ts`.

use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use jiff::Timestamp;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_types::{
    BacklogDemoteInput, BacklogPromoteInput, BacklogTask, BacklogTaskCreateInput, BacklogTaskUpdateInput,
    ImportSource, Number, Task,
};

use crate::handle::{handle, state};
use crate::window::{Answer, InProject, Window};
use crate::{Ids, Rows, Running, Shared, rows};

/// What the backlog needs besides [`Window`].
pub trait BacklogWindow: Window {
    /// `backlog.list`
    fn list_backlog(&self) -> Answer<Vec<BacklogTask>>;
    /// `backlog.create`
    fn create_backlog_task(&self, input: &BacklogTaskCreateInput) -> Answer<BacklogTask>;
    /// `backlog.update`
    fn update_backlog_task(&self, input: &BacklogTaskUpdateInput) -> Answer<BacklogTask>;
    /// `backlog.delete`
    fn delete_backlog_task(&self, id: &str) -> Answer<()>;
    /// `backlog.reorder`. `moved_id` is the row a drag moved.
    fn reorder_backlog(&self, ids: &[String], moved_id: Option<&str>) -> Answer<()>;
    /// `backlog.bulkDelete`
    fn delete_backlog_tasks(&self, ids: &[String]) -> Answer<()>;
    /// `backlog.promote`
    fn promote_backlog_tasks(&self, input: &BacklogPromoteInput) -> Answer<Vec<Task>>;
    /// `backlog.demote`
    fn demote_task(&self, input: &BacklogDemoteInput, project_id: Option<&str>) -> Answer<BacklogTask>;
    /// `backlog.renameLabel`
    fn rename_label(&self, old_name: &str, new_name: &str) -> Answer<Number>;
    /// `backlog.deleteLabel`
    fn delete_label(&self, name: &str) -> Answer<Number>;

    /// `loadBoard` of the board store, which nobody waits for.
    fn load_board(&self);
}

state! {
    /// The backlog of the open project, and its view.
    BacklogState,
    /// The parts of [`BacklogState`].
    BacklogField {
        items: Rows<BacklogTask> = Items "items",
        loading: bool = Loading "loading",
        /// Whether a first read has ended, well or not.
        hydrated: bool = Hydrated "hydrated",
        selected_ids: Ids = SelectedIds "selectedIds",
        show_new_dialog: bool = ShowNewDialog "showNewDialog",
        editing_item: Option<Shared<BacklogTask>> = EditingItem "editingItem",
        /// The task a dialog asks about before it is deleted.
        pending_delete_id: Option<String> = PendingDeleteId "pendingDeleteId",
        pending_bulk_delete: bool = PendingBulkDelete "pendingBulkDelete",
        /// The source whose import dialog is open.
        import_source: Option<Shared<ImportSource>> = ImportSource "importSource",
        /// The task the list scrolls to next.
        scroll_to_backlog_id: Option<String> = ScrollToBacklogId "scrollToBacklogId",
        search_query: String = SearchQuery "backlogSearchQuery",
        priority_filters: Shared<IndexSet<i64>> = PriorityFilters "backlogPriorityFilters",
        label_filters: Ids = LabelFilters "backlogLabelFilters",
    }
}

/// Takes a value out of a set, or puts it in when it is not there.
fn toggle<T: std::hash::Hash + Eq + Clone>(set: &mut Shared<IndexSet<T>>, value: T) {
    set.change(|set| {
        if !set.shift_remove(&value) {
            set.insert(value);
        }
    });
}

impl BacklogState {
    pub fn toggle_priority_filter(&mut self, priority: i64) {
        toggle(&mut self.priority_filters, priority);
    }

    pub fn toggle_label_filter(&mut self, label: &str) {
        toggle(&mut self.label_filters, label.to_owned());
    }

    pub fn clear_filters(&mut self) {
        self.priority_filters = Shared::default();
        self.label_filters = Shared::default();
    }

    pub fn toggle_selected(&mut self, id: &str) {
        toggle(&mut self.selected_ids, id.to_owned());
    }

    /// Selects these tasks and no others, or none when all of them are selected already.
    pub fn select_all(&mut self, ids: &[String]) {
        let all_selected = ids.iter().all(|id| self.selected_ids.contains(id));
        self.selected_ids = if all_selected {
            Shared::default()
        } else {
            Shared::new(ids.iter().cloned().collect())
        };
    }

    pub fn clear_selection(&mut self) {
        self.selected_ids = Shared::default();
    }

    fn append(&mut self, items: impl IntoIterator<Item = Shared<BacklogTask>>) {
        self.items.change(|held| held.extend(items));
    }

    /// Takes these tasks out of the list, and gives them back.
    fn take(&mut self, ids: &[String]) -> Vec<Shared<BacklogTask>> {
        let ids: HashSet<&String> = ids.iter().collect();
        let (taken, left) = self
            .items
            .iter()
            .cloned()
            .partition(|item| ids.contains(&item.id));
        self.items = Shared::new(left);
        taken
    }

    /// The tasks in the order of `ids`. One that is not named leaves the list, and a name nothing has is
    /// skipped, with its place left empty.
    fn put_in_order(&mut self, ids: &[String], moved_id: Option<&str>, now: &str) {
        let known: IndexMap<&str, &Shared<BacklogTask>> =
            self.items.iter().map(|item| (item.id.as_str(), item)).collect();
        let reordered = ids.iter().enumerate().filter_map(|(place, id)| {
            known.get(id.as_str()).map(|item| {
                item.with(|item| {
                    item.position = Number::from(place);
                    if moved_id == Some(id) {
                        now.clone_into(&mut item.updated_at);
                    }
                })
            })
        });
        self.items = Shared::new(reordered.collect());
    }
}

handle! {
    /// The backlog, and what can be done with it.
    Backlog: BacklogState, BacklogField, BacklogWindow, ()
}

impl Backlog {
    pub fn load_backlog(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            this.set(|state| state.loading = true);
            let items = this.window().list_backlog().await;
            if let Err(error) = &items {
                this.window().report_failure("backlog", "load", error);
            }
            this.set(|state| {
                if let Ok(items) = items {
                    state.items = Shared::new(rows(items));
                }
                state.loading = false;
                state.hydrated = true;
            });
        })
    }

    pub fn create_item(
        &self,
        input: &BacklogTaskCreateInput,
    ) -> Running<Result<Shared<BacklogTask>, CaughtError>> {
        self.then_append(self.window().create_backlog_task(input))
    }

    fn then_append(&self, made: Answer<BacklogTask>) -> Running<Result<Shared<BacklogTask>, CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let item = Shared::new(made.await?);
            this.set(|state| state.append([item.clone()]));
            Ok(item)
        })
    }

    pub fn update_item(
        &self,
        input: &BacklogTaskUpdateInput,
    ) -> Running<Result<Shared<BacklogTask>, CaughtError>> {
        let (this, updated) = (self.clone(), self.window().update_backlog_task(input));
        self.start(async move {
            let item = Shared::new(updated.await?);
            this.set(|state| {
                state.items.change(|items| {
                    for held in items.iter_mut().filter(|held| held.id == item.id) {
                        *held = item.clone();
                    }
                });
            });
            Ok(item)
        })
    }

    pub fn delete_item(&self, id: &str) -> Running<Result<(), CaughtError>> {
        let (this, deleted) = (self.clone(), self.window().delete_backlog_task(id));
        let id = id.to_owned();
        self.start(async move {
            deleted.await?;
            this.set(|state| {
                state.selected_ids.change(|selected| {
                    selected.shift_remove(&id);
                });
                state.take(&[id]);
            });
            Ok(())
        })
    }

    /// Puts the list in the order of `ids`, and saves it. `moved_id` is the task a drag moved. When it is not
    /// saved, the list is read again.
    pub fn reorder_items(&self, ids: Vec<String>, moved_id: Option<&str>) -> Running<()> {
        let (this, moved_id) = (self.clone(), moved_id.map(str::to_owned));
        self.start(async move {
            let now = Timestamp::from_millisecond(this.window().now()).unwrap_or_default();
            this.set(|state| state.put_in_order(&ids, moved_id.as_deref(), &to_iso_string(now)));
            if this
                .window()
                .reorder_backlog(&ids, moved_id.as_deref())
                .await
                .is_err()
            {
                drop(this.load_backlog());
            }
        })
    }

    pub fn bulk_delete(&self, ids: Vec<String>) -> Running<Result<(), CaughtError>> {
        let (this, deleted) = (self.clone(), self.window().delete_backlog_tasks(&ids));
        self.start(async move {
            deleted.await?;
            this.set(|state| {
                state.take(&ids);
                state.clear_selection();
            });
            Ok(())
        })
    }

    /// Moves tasks to a column of the board. They leave the list at once, and come back at its end when it
    /// fails, as in the original, not where they were.
    pub fn promote_items(
        &self,
        ids: Vec<String>,
        target_swimlane_id: &str,
    ) -> Running<Result<Vec<Task>, CaughtError>> {
        let this = self.clone();
        let target_swimlane_id = target_swimlane_id.to_owned();
        self.start(async move {
            let mut removed = Vec::new();
            this.set(|state| {
                removed = state.take(&ids);
                state.clear_selection();
            });
            let input = BacklogPromoteInput {
                backlog_task_ids: ids,
                target_swimlane_id,
            };
            let created = this.window().promote_backlog_tasks(&input).await;
            match &created {
                Ok(_) => this.window().load_board(),
                Err(error) => {
                    this.set(|state| state.append(removed));
                    this.window()
                        .toast_failure(t!("Couldn't promote tasks"), error, None);
                }
            }
            created
        })
    }

    /// Sends a task of the board to the backlog. `project` is the task's own project.
    pub fn demote_task(
        &self,
        input: &BacklogDemoteInput,
        project: InProject,
    ) -> Running<Result<Shared<BacklogTask>, CaughtError>> {
        let project_id = match project {
            InProject::Open => self.window().current_project_id(),
            InProject::Named(project_id) => project_id,
        };
        let this = self.clone();
        let added = self.then_append(self.window().demote_task(input, project_id.as_deref()));
        self.start(async move {
            let item = added.await?;
            this.window().load_board();
            Ok(item)
        })
    }

    pub fn rename_label(&self, old_name: &str, new_name: &str) -> Running<Result<(), CaughtError>> {
        self.then_read_all(self.window().rename_label(old_name, new_name))
    }

    pub fn delete_label(&self, name: &str) -> Running<Result<(), CaughtError>> {
        self.then_read_all(self.window().delete_label(name))
    }

    fn then_read_all(&self, change: Answer<Number>) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            change.await?;
            drop(this.load_backlog());
            this.window().load_board();
            Ok(())
        })
    }
}
