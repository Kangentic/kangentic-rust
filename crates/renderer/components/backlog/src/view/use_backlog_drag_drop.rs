//! Putting the backlog in another order by dragging its rows.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::core::use_hook;
use kangentic_shared_types::BacklogTask;
use kangentic_ui_kit::drag::DragEvent;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::backlog::Backlog;

use kangentic_ui_hooks::reactive::{Live, use_live};

/// The whole list after a drag of some of it. The rows a filter hides stay where they are, and the others take
/// their own places in the new order.
///
/// `new_display_order` has the rows that show, each once.
#[must_use]
pub fn compute_slot_reorder(new_display_order: &[&str], all_items: &[&str]) -> Vec<String> {
    let visible: HashSet<&str> = new_display_order.iter().copied().collect();
    let mut in_order = new_display_order.iter().copied();
    let mut place = |id: &str| {
        let id = if visible.contains(id) {
            in_order.next().unwrap_or(id)
        } else {
            id
        };
        id.to_owned()
    };
    all_items.iter().map(|id| place(id)).collect()
}

/// Takes the ids of the whole list in their new order, and the one that was dragged.
type Reorder = Rc<dyn Fn(Vec<String>, &str)>;

/// The drag of a backlog list. A clone is the same one.
///
/// Its `DragArea` takes `closest_center` for its collision, and calls [`Self::start`], [`Self::end`] and
/// [`Self::cancel`].
#[derive(Clone)]
pub struct BacklogDrag {
    active_id: Live<Option<String>>,
    reorder: Reorder,
}

fn ids(items: &[Shared<BacklogTask>]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}

impl BacklogDrag {
    #[must_use]
    pub fn new(reorder: Reorder) -> Self {
        Self {
            active_id: Live::default(),
            reorder,
        }
    }

    /// The row that is dragged now.
    #[must_use]
    pub fn active_id(&self) -> Option<String> {
        self.active_id.get().0.clone()
    }

    #[must_use]
    pub fn active_item(
        &self,
        display_items: &[Shared<BacklogTask>],
    ) -> Option<Shared<BacklogTask>> {
        let active_id = self.active_id()?;
        display_items
            .iter()
            .find(|item| item.id == active_id)
            .cloned()
    }

    pub fn start(&self, event: &DragEvent) {
        let id = event.active.id.to_string();
        self.active_id.set(|active| active.0 = Some(id));
    }

    pub fn cancel(&self) {
        self.active_id.set(|active| active.0 = None);
    }

    /// `display_items` are the rows as they show, sorted and filtered. `all_items` is the whole list by
    /// position.
    pub fn end(
        &self,
        event: &DragEvent,
        display_items: &[Shared<BacklogTask>],
        all_items: &[Shared<BacklogTask>],
    ) {
        self.cancel();
        let active_id = &event.active.id;
        let Some(over) = event.over.as_ref().filter(|over| over.id != *active_id) else {
            return;
        };
        let shown = ids(display_items);
        let index_of = |id: &str| shown.iter().position(|known| *known == id);
        let (Some(from), Some(to)) = (index_of(active_id), index_of(&over.id)) else {
            return;
        };
        let order = compute_slot_reorder(&array_move(&shown, from, to), &ids(all_items));
        (self.reorder)(order, active_id);
    }
}

/// The drag of the list a component shows: `useBacklogDragDrop`.
#[must_use]
pub fn use_backlog_drag_drop(backlog: &Backlog) -> BacklogDrag {
    let drag = use_hook(|| {
        let backlog = backlog.clone();
        BacklogDrag::new(Rc::new(move |ids, moved_id| {
            drop(backlog.reorder_items(ids, Some(moved_id)));
        }))
    });
    let _ = use_live(&drag.active_id);
    drag
}
