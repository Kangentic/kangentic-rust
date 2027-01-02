//! What `BoardManagerDialog.tsx` holds while it is open: the columns, the profiles and the automations as they are
//! saved and as the user has them now. Nothing here is sent before a save.

use std::ops::Deref;

use indexmap::IndexSet;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BoardProfile, BoardProfileEntry, ColumnAutomation, Swimlane, SwimlaneRole, Task,
};

use crate::automation::automation_drafts::{
    AutomationDraft, AutomationDraftsByColumn, describe_automation_changes, dirty_column_ids,
    drafts_by_column, find_empty_name, unreadable_columns,
};
use crate::column::column_drafts::{
    Columns, carry_unmapped_entry_keys, diff_strategy_against_base, fold_profile_over_draft,
    is_dirty, is_new_draft_id, is_order_changed, make_new_draft, reconcile_lane_order,
};
use crate::column::column_rail::ALL_COLUMNS_ID;

/// Why a save does not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingName {
    Column { column_id: String },
    Automation { column_id: String, row_id: String },
}

/// The title and the body of a toast that says why a column cannot be removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalRefusal {
    pub title: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManagerState {
    /// The columns as they are saved.
    pub originals: Columns,
    pub drafts: Columns,
    /// Columns that are not saved yet. They have no original.
    pub new_draft_ids: IndexSet<String>,
    pub lane_order: Vec<String>,
    /// The column that shows, or [`ALL_COLUMNS_ID`].
    pub active_id: String,
    /// Saved columns that a save will delete. Their originals stay, for their names.
    pub pending_delete_ids: IndexSet<String>,
    /// Whether the user moved a column. The order in the store does not count any more then.
    pub has_local_reorder: bool,
    /// The column whose name gets the keyboard once it shows.
    pub auto_focus_name_id: Option<String>,
    pub profile_originals: Vec<BoardProfile>,
    pub profile_drafts: Vec<BoardProfile>,
    pub active_profile_id: Option<String>,
    pub automation_originals: AutomationDraftsByColumn,
    pub automation_drafts: AutomationDraftsByColumn,
    pub automations_touched: bool,
    /// Columns with an automation this version cannot show. A save sends no list for them.
    pub unreadable_automations: IndexSet<String>,
}

fn columns_of<Lane: Deref<Target = Swimlane>>(swimlanes: &[Lane]) -> Columns {
    swimlanes
        .iter()
        .map(|lane| (lane.id.clone(), Swimlane::clone(lane)))
        .collect()
}

/// As the original compares two lists of profiles, where the order of the columns in one counts.
fn as_text(profiles: &[BoardProfile]) -> Option<String> {
    serde_json::to_string(profiles).ok()
}

impl ManagerState {
    #[must_use]
    pub fn new<Lane: Deref<Target = Swimlane>>(
        initial_column_id: Option<&str>,
        swimlanes: &[Lane],
        profiles: &[BoardProfile],
        automations: &[ColumnAutomation],
    ) -> Self {
        let originals = columns_of(swimlanes);
        let active_id = initial_column_id.filter(|id| originals.contains_key(*id));
        let automation_drafts = drafts_by_column(automations);
        Self {
            drafts: originals.clone(),
            originals,
            new_draft_ids: IndexSet::new(),
            lane_order: reconcile_lane_order(&[], swimlanes, false, &IndexSet::new()),
            active_id: active_id.unwrap_or(ALL_COLUMNS_ID).to_owned(),
            pending_delete_ids: IndexSet::new(),
            has_local_reorder: false,
            auto_focus_name_id: None,
            profile_originals: profiles.to_vec(),
            profile_drafts: profiles.to_vec(),
            active_profile_id: None,
            automation_originals: automation_drafts.clone(),
            automation_drafts,
            automations_touched: false,
            unreadable_automations: unreadable_columns(automations),
        }
    }

    /// Takes in the columns of the store. A column the user changed keeps the user's values.
    pub fn follow_columns<Lane: Deref<Target = Swimlane>>(&mut self, swimlanes: &[Lane]) {
        let originals = std::mem::replace(&mut self.originals, columns_of(swimlanes));
        for (id, lane) in &self.originals {
            // It is in the store until the save, and has no draft any more.
            if self.pending_delete_ids.contains(id) {
                continue;
            }
            let draft = self.drafts.get(id);
            if draft.is_none_or(|draft| !is_dirty(draft, originals.get(id))) {
                self.drafts.insert(id.clone(), lane.clone());
            }
        }
        let saved = &self.originals;
        self.drafts
            .retain(|id, _| is_new_draft_id(id) || saved.contains_key(id));
        self.lane_order = reconcile_lane_order(
            &self.lane_order,
            swimlanes,
            self.has_local_reorder,
            &self.pending_delete_ids,
        );
    }

    /// The original asks for the fields of each type while it draws, so a type of a newer version ends the drawing.
    pub fn check_types(&self) -> Result<(), &'static str> {
        if self.unreadable_automations.is_empty() {
            Ok(())
        } else {
            Err("Cannot read properties of undefined (reading 'fields')")
        }
    }

    /// Takes in the profiles of the store, unless the user changed one.
    pub fn follow_profiles(&mut self, profiles: &[BoardProfile]) {
        if self.are_profiles_dirty() {
            return;
        }
        self.profile_drafts = profiles.to_vec();
        self.profile_originals = profiles.to_vec();
        let is_there = |id: &String| profiles.iter().any(|profile| profile.id == *id);
        self.active_profile_id = self.active_profile_id.take().filter(is_there);
    }

    /// Takes in the automations of the store. The user's stay from the first change on.
    pub fn follow_automations(&mut self, automations: &[ColumnAutomation]) {
        self.automation_originals = drafts_by_column(automations);
        self.unreadable_automations = unreadable_columns(automations);
        if !self.automations_touched {
            self.automation_drafts = self.automation_originals.clone();
        }
    }

    #[must_use]
    pub fn is_overview(&self) -> bool {
        self.active_id == ALL_COLUMNS_ID
    }

    #[must_use]
    pub fn active_profile(&self) -> Option<&BoardProfile> {
        let id = self.active_profile_id.as_ref()?;
        self.profile_drafts.iter().find(|profile| profile.id == *id)
    }

    /// A column as it is under the profile that shows.
    #[must_use]
    pub fn shown_column(&self, id: &str) -> Option<Swimlane> {
        let base = self.drafts.get(id)?;
        Some(fold_profile_over_draft(base, self.active_profile()))
    }

    /// The column that shows, or `None` for the overview.
    #[must_use]
    pub fn active_column(&self) -> Option<Swimlane> {
        self.shown_column(&self.active_id)
    }

    /// The place of a column among the others, from 1. 0 for one that is not there.
    #[must_use]
    pub fn place_of(&self, id: &str) -> usize {
        let place = self.lane_order.iter().position(|entry| entry == id);
        place.map_or(0, |place| place + 1)
    }

    #[must_use]
    pub fn rows_of(&self, column_id: &str) -> &[AutomationDraft] {
        self.automation_drafts
            .get(column_id)
            .map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn is_column_changed(&self, id: &str) -> bool {
        let draft = self.drafts.get(id);
        self.new_draft_ids.contains(id)
            || draft.is_none_or(|draft| is_dirty(draft, self.originals.get(id)))
    }

    #[must_use]
    pub fn dirty_ids(&self) -> Vec<&String> {
        let order = self.lane_order.iter();
        order.filter(|id| self.is_column_changed(id)).collect()
    }

    #[must_use]
    pub fn is_order_dirty(&self) -> bool {
        is_order_changed(&self.lane_order, &self.originals, &self.pending_delete_ids)
    }

    #[must_use]
    pub fn are_profiles_dirty(&self) -> bool {
        as_text(&self.profile_drafts) != as_text(&self.profile_originals)
    }

    #[must_use]
    pub fn are_automations_dirty(&self) -> bool {
        !dirty_column_ids(&self.automation_originals, &self.automation_drafts).is_empty()
    }

    #[must_use]
    pub fn has_changes(&self) -> bool {
        !self.pending_delete_ids.is_empty()
            || !self.dirty_ids().is_empty()
            || self.is_order_dirty()
            || self.are_profiles_dirty()
            || self.are_automations_dirty()
    }

    /// One line for each column whose automations changed.
    #[must_use]
    pub fn automation_changes(&self) -> Vec<String> {
        describe_automation_changes(&self.automation_originals, &self.automation_drafts, |id| {
            let name = self.drafts.get(id).map(|column| js::trim(&column.name));
            let name = name.filter(|name| !name.is_empty());
            name.map_or_else(|| t!("Untitled column"), str::to_owned)
        })
    }

    /// Adds a column before Done, or at the end where there is no Done, and shows it.
    pub fn add_column<Lane: Deref<Target = Swimlane>>(
        &mut self,
        swimlanes: &[Lane],
        board_id: String,
        created_at: String,
    ) {
        let draft = make_new_draft(board_id, created_at);
        let id = draft.id.clone();
        self.drafts.insert(id.clone(), draft);
        self.new_draft_ids.insert(id.clone());
        let is_done = |id: &String| {
            let lane = swimlanes.iter().find(|lane| lane.id == *id);
            lane.is_some_and(|lane| {
                lane.role
                    .as_ref()
                    .is_some_and(|role| *role == SwimlaneRole::Done)
            })
        };
        let at = self.lane_order.iter().position(is_done);
        self.lane_order
            .insert(at.unwrap_or(self.lane_order.len()), id.clone());
        self.active_id.clone_from(&id);
        self.auto_focus_name_id = Some(id);
    }

    /// Changes the column that shows. Under a profile only what differs from the column is kept, in the profile.
    pub fn update_active(&mut self, update: impl FnOnce(&mut Swimlane)) {
        let Some(profile_id) = self.active_profile_id.clone() else {
            if let Some(column) = self.drafts.get_mut(&self.active_id) {
                update(column);
            }
            return;
        };
        let Some(base) = self.drafts.get(&self.active_id) else {
            return;
        };
        let mut edited = fold_profile_over_draft(base, self.active_profile());
        update(&mut edited);
        let changed = diff_strategy_against_base(&edited, base);
        let mut profiles = self.profile_drafts.iter_mut();
        let Some(profile) = profiles.find(|profile| profile.id == profile_id) else {
            return;
        };
        let entry = BoardProfileEntry {
            plan_exit_target: carry_unmapped_entry_keys(profile.columns.get(&self.active_id))
                .plan_exit_target,
            ..changed
        };
        if entry == BoardProfileEntry::default() {
            profile.columns.shift_remove(&self.active_id);
        } else {
            profile.columns.insert(self.active_id.clone(), entry);
        }
    }

    pub fn rename_active_profile(&mut self, name: &str) {
        let id = self.active_profile_id.as_ref();
        let mut profiles = self.profile_drafts.iter_mut();
        if let Some(profile) = profiles.find(|profile| Some(&profile.id) == id) {
            name.clone_into(&mut profile.name);
        }
    }

    /// Adds a profile and shows it. A copy starts with what the profile that shows changes, any other with nothing.
    pub fn add_profile(&mut self, id: String, name: String, is_copy: bool) {
        let copied = self.active_profile().filter(|_| is_copy);
        let columns = copied
            .map(|profile| profile.columns.clone())
            .unwrap_or_default();
        self.active_profile_id = Some(id.clone());
        self.profile_drafts.push(BoardProfile {
            id,
            name,
            columns,
            description: None,
        });
    }

    pub fn delete_active_profile(&mut self) {
        if let Some(id) = self.active_profile_id.take() {
            self.profile_drafts.retain(|profile| profile.id != id);
        }
    }

    /// Changes a column itself, whatever profile shows.
    pub fn update_column(&mut self, id: &str, update: impl FnOnce(&mut Swimlane)) {
        if let Some(column) = self.drafts.get_mut(id) {
            update(column);
        }
    }

    pub fn update_rows(
        &mut self,
        column_id: &str,
        update: impl FnOnce(&[AutomationDraft]) -> Vec<AutomationDraft>,
    ) {
        self.automations_touched = true;
        let rows = update(self.rows_of(column_id));
        self.automation_drafts.insert(column_id.to_owned(), rows);
    }

    pub fn reorder(&mut self, order: Vec<String>) {
        self.has_local_reorder = true;
        self.lane_order = order;
    }

    /// Shows the column that is `delta` places further, round and round, with the overview before the first.
    pub fn cycle(&mut self, delta: isize) {
        let overview = ALL_COLUMNS_ID.to_owned();
        let ids: Vec<&String> = [&overview].into_iter().chain(&self.lane_order).collect();
        let Some(at) = ids.iter().position(|id| **id == self.active_id) else {
            return;
        };
        let next = at.checked_add_signed(delta);
        let next = next.map_or(ids.len() - 1, |next| next % ids.len());
        self.active_id = ids[next].clone();
    }

    /// Takes a column out of the dialog. When it showed, the one in its place shows, or the one before the last.
    pub fn remove_locally(&mut self, id: &str) {
        self.drafts.shift_remove(id);
        self.new_draft_ids.shift_remove(id);
        let at = self.lane_order.iter().position(|entry| entry == id);
        self.lane_order.retain(|entry| entry != id);
        if self.active_id == id {
            let last = self.lane_order.len().saturating_sub(1);
            let neighbour = self.lane_order.get(at.unwrap_or_default().min(last));
            self.active_id = neighbour.map_or_else(|| ALL_COLUMNS_ID.to_owned(), Clone::clone);
        }
    }

    /// Leaves the deletion of the column that shows to the save.
    pub fn stage_removal(&mut self) {
        let id = self.active_id.clone();
        self.remove_locally(&id);
        self.pending_delete_ids.insert(id);
    }

    /// The name of a column, without spaces around it.
    #[must_use]
    pub fn name_or_untitled(&self, id: &str) -> String {
        let name = self.drafts.get(id).map(|column| js::trim(&column.name));
        let name = name.filter(|name| !name.is_empty());
        name.map_or_else(|| t!("Untitled"), str::to_owned)
    }

    /// A column with tasks in it cannot be removed. The main process asks this again when the board is saved.
    #[must_use]
    pub fn removal_refusal<Row: Deref<Target = Task>>(
        &self,
        id: &str,
        tasks: &[Row],
    ) -> Option<RemovalRefusal> {
        let task_count = tasks.iter().filter(|task| task.swimlane_id == id).count();
        (task_count > 0).then(|| RemovalRefusal {
            title: t!("Can't remove \"{name}\"", name = self.name_or_untitled(id)),
            message: t!(
                "{taskCount, plural, one {Move or delete its task first.} other {Move or delete all # tasks first.}}",
                taskCount = task_count
            ),
        })
    }

    /// The first thing without a name. An automation can only get here as the copy of a copy.
    #[must_use]
    pub fn missing_name(&self) -> Option<MissingName> {
        let is_unnamed = |id: &&String| {
            let column = self.drafts.get(*id);
            column.is_some_and(|column| js::trim(&column.name).is_empty())
        };
        if let Some(id) = self.lane_order.iter().find(is_unnamed) {
            return Some(MissingName::Column {
                column_id: id.clone(),
            });
        }
        self.automation_drafts.iter().find_map(|(column_id, rows)| {
            find_empty_name(rows).map(|row| MissingName::Automation {
                column_id: column_id.clone(),
                row_id: row.id.clone(),
            })
        })
    }

    /// Puts a column that was just made in the place of its draft. The store can have brought it here already.
    pub fn settle_created(&mut self, draft_id: &str, created: &Swimlane) {
        self.drafts.shift_remove(draft_id);
        self.drafts.insert(created.id.clone(), created.clone());
        self.originals.insert(created.id.clone(), created.clone());
        self.new_draft_ids.shift_remove(draft_id);
        let order = std::mem::take(&mut self.lane_order).into_iter();
        let order = order.map(|id| {
            if id == draft_id {
                created.id.clone()
            } else {
                id
            }
        });
        self.lane_order = order.collect::<IndexSet<String>>().into_iter().collect();
        if self.active_id == draft_id {
            self.active_id.clone_from(&created.id);
        }
    }
}
