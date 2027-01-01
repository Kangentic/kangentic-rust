//! The save of `BoardManagerDialog.tsx`: `handleSave`.
//!
//! It works from the board as it was when the save started. What is saved is taken into the dialog bit by bit, so
//! that after a failure a second save sends only the rest.

use std::collections::HashMap;

use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::{ListForm, Locale, join_list, language, t, uppercase};
use kangentic_shared_content::board::profile_references::{
    DeletedColumn, prune_profile_references,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::columns_on_same_board;
use kangentic_shared_types::BoardProfile;
use kangentic_ui_hooks::ipc_error::{
    as_sentence, describe_ipc_error, ipc_error_was_reported, rejection_message,
};
use kangentic_ui_stores::Board;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::window::InProject;

use crate::automation::automation_drafts::{
    ColumnRename, plan_automation_save, prune_column_rows, remap_draft_ids,
    rename_columns_in_drafts,
};
use crate::column::column_drafts::{build_create_input, build_update_input, is_new_draft_id};
use crate::manager_state::ManagerState;

/// Changes what the dialog holds, unless the dialog is gone.
pub type Take<'dialog> = &'dialog dyn Fn(Box<dyn FnOnce(&mut ManagerState)>);

/// Where a save goes.
pub struct BoardSave {
    pub board: Board,
    pub toasts: Toasts,
    /// The project that was open when the dialog opened. Another one can be open before the save is over.
    pub project_id: Option<String>,
}

/// How many columns of each kind are saved.
#[derive(Default)]
struct Saved {
    updates: usize,
    creates: usize,
    deletes: usize,
    automation_columns: usize,
}

/// `new Error(message)`
fn error_saying(message: String) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message,
        ..CaughtError::default()
    }
}

/// What failed as an error, also when it was thrown as something else.
fn as_error(error: CaughtError) -> CaughtError {
    if error.name.is_some() {
        error
    } else {
        error_saying(error.message)
    }
}

fn pruned(profiles: &[BoardProfile], column: &DeletedColumn) -> Vec<BoardProfile> {
    prune_profile_references(profiles, column).profiles
}

/// "a, b and c"
fn join_parts(parts: &[String]) -> String {
    let Some((last, leading)) = parts.split_last() else {
        return String::new();
    };
    if leading.is_empty() {
        return last.clone();
    }
    t!(
        "{leadingParts} and {lastPart}",
        leadingParts = join_list(language(), ListForm::Short, leading),
        lastPart = last
    )
}

fn with_capital(locale: Locale, text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        // Half of a pair has no capital.
        Some(first) if first.len_utf16() == 1 => {
            uppercase(locale, first.encode_utf8(&mut [0; 4])) + characters.as_str()
        }
        _ => text.to_owned(),
    }
}

impl BoardSave {
    fn project(&self) -> InProject {
        self.project_id.clone().into()
    }

    /// Saves all that changed since the board was saved last, and tells the user. The answer is whether all of it
    /// is saved.
    ///
    /// `start` has a name for every column and automation, and at least one change.
    pub async fn run(&self, start: &ManagerState, take: Take<'_>) -> bool {
        let mut saved = Saved::default();
        let mut first_error = None::<CaughtError>;
        // The list as the last step sends it. A deleted column goes out of it too, or that step would bring it back.
        let mut profiles = start.profile_drafts.clone();

        self.delete_columns(start, take, &mut saved, &mut first_error, &mut profiles)
            .await;
        self.update_columns(start, take, &mut saved, &mut first_error)
            .await;
        let new_ids = self
            .create_columns(start, take, &mut saved, &mut first_error)
            .await;
        if saved.creates > 0 || saved.deletes > 0 || start.is_order_dirty() {
            let order = start.lane_order.iter();
            let order = order.map(|id| new_ids.get(id).unwrap_or(id));
            let order = order.filter(|id| !is_new_draft_id(id)).cloned().collect();
            // It tells the user itself when it fails.
            self.board.reorder_swimlanes(order, self.project()).await;
        }
        if first_error.is_none() {
            self.save_automations(start, take, &new_ids, &mut saved, &mut first_error)
                .await;
        }
        let are_profiles_dirty = start.are_profiles_dirty();
        if first_error.is_none() && are_profiles_dirty {
            let sent = self
                .board
                .save_board_profiles(profiles.clone(), self.project());
            if sent.await {
                take(Box::new(move |state| state.profile_originals = profiles));
            } else {
                first_error = Some(error_saying(t!("Couldn't save profiles")));
            }
        }

        let toast = match &first_error {
            Some(error) => failure_toast(error, &saved),
            None => success_toast(&saved, start.is_order_dirty(), are_profiles_dirty),
        };
        self.toasts.add_toast(toast);
        first_error.is_none()
    }

    /// They come first, so that the order that is sent later has only columns that are there.
    async fn delete_columns(
        &self,
        start: &ManagerState,
        take: Take<'_>,
        saved: &mut Saved,
        first_error: &mut Option<CaughtError>,
        profiles: &mut Vec<BoardProfile>,
    ) {
        for id in &start.pending_delete_ids {
            // Profiles name a column by it too, so it is English in every language.
            let name = start.originals.get(id);
            let name = name.map_or_else(|| "column".to_owned(), |column| column.name.clone());
            let on_board = columns_on_same_board(start.originals.values(), Some(id));
            let deleted = DeletedColumn::new(id, &name, on_board);
            match self.board.delete_swimlane(id, self.project()).await {
                Ok(()) => {
                    *profiles = pruned(profiles, &deleted);
                    saved.deletes += 1;
                    let id = id.clone();
                    take(Box::new(move |state| {
                        state.pending_delete_ids.shift_remove(&id);
                        state.originals.shift_remove(&id);
                        state.profile_drafts = pruned(&state.profile_drafts, &deleted);
                        state.profile_originals = pruned(&state.profile_originals, &deleted);
                    }));
                }
                Err(error) => {
                    first_error.get_or_insert_with(|| {
                        error_saying(if error.name.is_some() {
                            t!(
                                "Couldn't delete \"{deletedColumnName}\": {reasonText}",
                                deletedColumnName = name,
                                reasonText = rejection_message(&error)
                            )
                        } else {
                            t!(
                                "Couldn't delete \"{deletedColumnName}\"",
                                deletedColumnName = name
                            )
                        })
                    });
                }
            }
        }
    }

    /// All at once. One that fails stops no other.
    async fn update_columns(
        &self,
        start: &ManagerState,
        take: Take<'_>,
        saved: &mut Saved,
        first_error: &mut Option<CaughtError>,
    ) {
        let order = start.lane_order.iter();
        let changed =
            order.filter(|id| !start.new_draft_ids.contains(*id) && start.is_column_changed(id));
        let sent: Vec<_> = changed
            .filter_map(|id| {
                let input = build_update_input(start.drafts.get(id)?, start.originals.get(id)?);
                Some((id, self.board.update_swimlane(input, self.project())))
            })
            .collect();
        let mut answers = Vec::with_capacity(sent.len());
        for (id, answer) in sent {
            answers.push((id.clone(), answer.await));
        }
        for (id, answer) in answers {
            match answer {
                Ok(column) => {
                    saved.updates += 1;
                    take(Box::new(move |state| {
                        state.originals.insert(id.clone(), (*column).clone());
                        state.drafts.insert(id, (*column).clone());
                    }));
                }
                Err(error) => {
                    first_error.get_or_insert_with(|| as_error(error));
                }
            }
        }
    }

    /// One after another, because the main process puts each at the end. The first failure stops them. The answer is
    /// the id each draft got.
    async fn create_columns(
        &self,
        start: &ManagerState,
        take: Take<'_>,
        saved: &mut Saved,
        first_error: &mut Option<CaughtError>,
    ) -> HashMap<String, String> {
        let mut new_ids = HashMap::new();
        for draft_id in &start.lane_order {
            let Some(draft) = start.drafts.get(draft_id) else {
                continue;
            };
            if !start.new_draft_ids.contains(draft_id) {
                continue;
            }
            let sent = self
                .board
                .create_swimlane(build_create_input(draft), self.project());
            match sent.await {
                Ok(created) => {
                    new_ids.insert(draft_id.clone(), created.id.clone());
                    saved.creates += 1;
                    let draft_id = draft_id.clone();
                    take(Box::new(move |state| {
                        state.settle_created(&draft_id, &created)
                    }));
                }
                Err(error) => {
                    first_error.get_or_insert_with(|| as_error(error));
                    break;
                }
            }
        }
        new_ids
    }

    /// After the columns, so that those of a new column can go under the id it got.
    ///
    /// The original's bug: the dialog keeps the automations of a new column under the id of the draft. When the save
    /// stops after the column was made, the next one sends them for a column that is not there.
    async fn save_automations(
        &self,
        start: &ManagerState,
        take: Take<'_>,
        new_ids: &HashMap<String, String>,
        saved: &mut Saved,
        first_error: &mut Option<CaughtError>,
    ) {
        let mut drafts = start.automation_drafts.clone();
        // In the order they were made.
        for draft_id in &start.lane_order {
            if let Some(id) = new_ids.get(draft_id) {
                drafts = remap_draft_ids(&drafts, draft_id, id);
            }
        }
        for id in &start.pending_delete_ids {
            drafts = prune_column_rows(&drafts, id);
        }
        // An automation that names a column gets its new name. All at once, so that a name one column gives to
        // another is not renamed twice.
        let renames = start.drafts.iter().filter_map(|(id, column)| {
            let old_name = &start.originals.get(id)?.name;
            let is_renamed = !old_name.is_empty()
                && !js::trim(&column.name).is_empty()
                && *old_name != column.name;
            is_renamed.then(|| ColumnRename {
                old_name: old_name.clone(),
                new_name: column.name.clone(),
            })
        });
        let renames: Vec<ColumnRename> = renames.collect();
        drafts = rename_columns_in_drafts(&drafts, &renames);

        for entry in plan_automation_save(&start.automation_originals, &drafts) {
            let id = entry.column_id;
            let column_name = || {
                let name = start.drafts.get(&id).map(|column| column.name.clone());
                name.unwrap_or_else(|| t!("column", context: "column name fallback"))
            };
            // The list replaces all the column has, and it lacks a row this version cannot show. A deleted column
            // has nothing left to lose.
            if start.unreadable_automations.contains(&id) && !start.pending_delete_ids.contains(&id)
            {
                first_error.get_or_insert_with(|| {
                    error_saying(t!(
                        "Couldn't save automations on \"{columnName}\"",
                        columnName = column_name()
                    ))
                });
                continue;
            }
            let sent =
                self.board
                    .replace_automations_for_column(&id, entry.automations, self.project());
            match sent.await {
                Ok(()) => {
                    saved.automation_columns += 1;
                    let rows = drafts.get(&id).cloned().unwrap_or_default();
                    take(Box::new(move |state| {
                        state.automation_originals.insert(id, rows);
                    }));
                }
                Err(error) => {
                    first_error.get_or_insert_with(|| {
                        let name = column_name();
                        error_saying(if error.name.is_some() {
                            t!(
                                "Couldn't save automations on \"{columnName}\": {reasonText}",
                                columnName = name,
                                reasonText = rejection_message(&error)
                            )
                        } else {
                            t!(
                                "Couldn't save automations on \"{columnName}\"",
                                columnName = name
                            )
                        })
                    });
                }
            }
        }
    }
}

fn failure_toast(error: &CaughtError, saved: &Saved) -> NewToast {
    let mut parts = Vec::new();
    let saved_total = saved.updates + saved.creates + saved.deletes;
    if saved_total > 0 {
        parts.push(t!(
            "{savedTotal, plural, one {# column} other {# columns}}",
            savedTotal = saved_total
        ));
    }
    if saved.automation_columns > 0 {
        parts.push(t!(
            "automations on {savedAutomationColumns, plural, one {# column} other {# columns}}",
            savedAutomationColumns = saved.automation_columns
        ));
    }
    let reason = as_sentence(&describe_ipc_error(error, Some("")));
    let (title, message) = if parts.is_empty() {
        (t!("Couldn't save"), reason)
    } else {
        let message = t!(
            "{reason} Saved {savedBeforeFailing} before failing.",
            reason = reason,
            savedBeforeFailing = join_parts(&parts)
        );
        (t!("Save stopped partway"), message)
    };
    NewToast {
        reported: ipc_error_was_reported(error),
        ..NewToast::timed(ToastVariant::Error, title, message)
    }
}

fn success_toast(saved: &Saved, is_order_dirty: bool, are_profiles_dirty: bool) -> NewToast {
    let mut parts = Vec::new();
    if saved.updates > 0 {
        parts.push(t!(
            "saved {savedUpdates, plural, one {# column} other {# columns}}",
            savedUpdates = saved.updates
        ));
    }
    if saved.creates > 0 {
        parts.push(t!(
            "created {savedCreates, plural, one {# column} other {# columns}}",
            savedCreates = saved.creates
        ));
    }
    if saved.deletes > 0 {
        parts.push(t!(
            "deleted {savedDeletes, plural, one {# column} other {# columns}}",
            savedDeletes = saved.deletes
        ));
    }
    if is_order_dirty {
        parts.push(t!("updated the column order"));
    }
    if are_profiles_dirty {
        parts.push(t!("saved profiles"));
    }
    if saved.automation_columns > 0 {
        parts.push(t!("saved automations"));
    }
    let summary = if parts.is_empty() {
        t!("no changes to save")
    } else {
        join_parts(&parts)
    };
    let sentence = with_capital(language(), &summary);
    NewToast::timed(
        ToastVariant::Info,
        t!("Board saved"),
        t!("{sentence}.", sentence = sentence),
    )
}
