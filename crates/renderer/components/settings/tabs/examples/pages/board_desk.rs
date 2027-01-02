//! What the Shortcuts and Prompts tabs need of the board: its store, its files, and the drag of a list.
#![allow(dead_code, reason = "each test and the pages use a part of it")]

use std::future::ready;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_i18n::language;
use kangentic_shared_content::board::prompts::apply_board_prompt_change;
use kangentic_shared_types::*;
use kangentic_ui_common::asking::{go_on, use_life};
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over};
use kangentic_ui_stores::window::Answer;
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_utils_board::input::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text,
    drag_started_text, sortable_role_description,
};
use serde_json::{Value, json};

use super::desk::{Desk, MainProcess};
use super::keyboard::FocusWay;

/// `kangentic.json` and `kangentic.local.json`, as far as the tabs change them.
pub struct BoardFiles {
    pub team: Vec<Value>,
    pub local: Vec<Value>,
    pub prompts: BoardPromptFiles,
    /// The tab hears of no change of the prompts by itself.
    pub is_quiet: bool,
    readers: Vec<Rc<dyn Fn()>>,
}

impl Default for BoardFiles {
    fn default() -> Self {
        Self {
            team: Vec::new(),
            local: Vec::new(),
            prompts: BoardPromptFiles {
                team: Vec::new(),
                local: Vec::new(),
            },
            is_quiet: false,
            readers: Vec::new(),
        }
    }
}

impl MainProcess {
    /// Puts shortcuts, each with its `source`, in the files.
    pub fn keep_shortcuts(&self, shortcuts: &[Value]) {
        let from = |source: &str| {
            let rows = shortcuts.iter().filter(|row| row["source"] == source);
            let rows = rows.cloned().map(|mut row| {
                if let Some(row) = row.as_object_mut() {
                    row.shift_remove("source");
                }
                row
            });
            rows.collect()
        };
        let mut files = self.files.borrow_mut();
        (files.team, files.local) = (from("team"), from("local"));
    }

    /// What `boardConfig.getShortcuts` answers.
    pub fn shortcuts(&self) -> Value {
        let files = self.files.borrow();
        let with_source = |rows: &[Value], source: &str| {
            let rows = rows.iter().cloned().map(|mut row| {
                row["source"] = json!(source);
                row
            });
            rows.collect::<Vec<_>>()
        };
        json!(
            [
                with_source(&files.team, "team"),
                with_source(&files.local, "local")
            ]
            .concat()
        )
    }

    /// Tells the tab that the prompts in the files changed.
    pub fn push_prompts(&self) {
        let readers = self.files.borrow().readers.clone();
        for read in readers {
            read();
        }
    }

    /// What main does with a change of the files, and what it answers.
    pub fn change_files(&self, name: &str, given: &Value) -> Option<Value> {
        match name {
            "boardConfig.setShortcuts" => {
                let rows = given[0].as_array()?.clone();
                let mut files = self.files.borrow_mut();
                if given[1] == "team" {
                    files.team = rows;
                } else {
                    files.local = rows;
                }
                Some(Value::Null)
            }
            "boardConfig.applyPromptChange" => {
                let change = serde_json::from_value(given[1].clone()).ok()?;
                let result =
                    apply_board_prompt_change(&self.files.borrow().prompts, &change, language());
                if let BoardPromptChangeResult::Ok { files, .. } = &result {
                    self.files.borrow_mut().prompts = files.clone();
                    if !self.files.borrow().is_quiet {
                        self.push_prompts();
                    }
                }
                Some(json!(result))
            }
            _ => None,
        }
    }
}

/// `useProjectBoardPromptFiles`, which another crate has. `at_once` has the files in the first drawing already, as the
/// stand-in of `../../fixtures/stand-ins` does.
pub fn use_prompt_files(main: &Rc<MainProcess>, at_once: bool) -> Option<Shared<BoardPromptFiles>> {
    let mut read = use_signal(|| at_once.then(|| Shared::new(main.files.borrow().prompts.clone())));
    let life = use_life();
    let ask = use_hook(|| {
        let asks = main.clone();
        let ask: Rc<dyn Fn()> = Rc::new(move || {
            let (main, life) = (asks.clone(), life.clone());
            drop(go_on(async move {
                let prompts = json!(main.files.borrow().prompts);
                let answer = main.read("boardConfig.getPrompts", prompts).await;
                if life.is_over() {
                    return;
                }
                match answer {
                    Ok(answer) => {
                        let files = serde_json::from_value::<BoardPromptFiles>(answer).ok();
                        if read.peek().as_deref() != files.as_ref() {
                            read.set(files.map(Shared::new));
                        }
                    }
                    Err(error) => main.report("board_prompts", "read", &error),
                }
            }));
        });
        main.files.borrow_mut().readers.push(ask.clone());
        ask
    });
    use_effect(move || ask());
    read()
}

fn failed<T: 'static>() -> Answer<T> {
    let error = kangentic_error_reporting::handled_error_copy::CaughtError {
        message: "nothing answers here".to_owned(),
        ..Default::default()
    };
    Box::pin(ready(Err(error)))
}

/// Functions that do nothing, and ones that fail.
macro_rules! quiet {
    ($(fn $name:ident($($argument:ty),*) $(-> Answer<$answer:ty>)?;)*) => {
        $(quiet!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { failed() }
    };
}

impl BoardWindow for Desk {
    fn shortcuts(&self) -> Answer<Vec<BoardConfigGetShortcutsResultItem>> {
        let answer = self
            .main
            .read("boardConfig.getShortcuts", self.main.shortcuts());
        Box::pin(async move {
            serde_json::from_value(answer.await?).map_err(|error| {
                tracing::error!(%error, "the shortcuts could not be read");
                kangentic_error_reporting::handled_error_copy::CaughtError::default()
            })
        })
    }

    fn on_bulk_delete_progress(&self, _: Box<dyn Fn(TaskBulkDeleteProgress)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(false))
    }

    fn is_first_run_over(&self) -> bool {
        true
    }

    fn saved_open_board(&self, _: &str) -> Option<String> {
        None
    }

    fn save_open_board(&self, _: &str, _: &str) {}

    fn ensure_icons(&self, _: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        None
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(ready(()))
    }

    fn refused_board_move(&self, _: &Task, _: &str, _: &[Shared<Swimlane>]) -> Option<String> {
        None
    }

    fn refuse_restore_if_locked(&self, _: &Task, _: Option<&Swimlane>) -> bool {
        false
    }

    fn is_workflow_lock_message(&self, _: &str, _: &Task) -> bool {
        false
    }

    quiet! {
        fn list_tasks() -> Answer<Vec<Task>>;
        fn list_archived_tasks() -> Answer<Vec<Task>>;
        fn list_archived_preview(u32) -> Answer<BoardArchivedPreview>;
        fn create_task(&TaskCreateInput, Option<&str>) -> Answer<Task>;
        fn update_task(&TaskUpdateInput, Option<&str>) -> Answer<Task>;
        fn delete_task(&str, Option<&str>) -> Answer<()>;
        fn move_task(&TaskMoveInput, Option<&str>) -> Answer<()>;
        fn set_runtime_override(&TaskSetRuntimeOverrideInput, Option<&str>) -> Answer<TaskSetRuntimeOverrideResult>;
        fn unarchive_task(&TaskUnarchiveInput, Option<&str>) -> Answer<Task>;
        fn bulk_delete_tasks(&[String], Option<&str>) -> Answer<TaskBulkDeleteResult>;
        fn bulk_unarchive_tasks(&[String], &str, Option<&str>) -> Answer<()>;
        fn list_swimlanes() -> Answer<Vec<Swimlane>>;
        fn create_swimlane(&SwimlaneCreateInput, Option<&str>) -> Answer<Swimlane>;
        fn update_swimlane(&SwimlaneUpdateInput, Option<&str>) -> Answer<Swimlane>;
        fn delete_swimlane(&str, Option<&str>) -> Answer<()>;
        fn reorder_swimlanes(&[String], Option<&str>) -> Answer<()>;
        fn list_automations(Option<&str>) -> Answer<Vec<ColumnAutomation>>;
        fn replace_automations_for_column(&str, &[AutomationWriteInput], Option<&str>) -> Answer<()>;
        fn run_automation_again(&str, &str, Option<&str>) -> Answer<AutomationRunAgainResult>;
        fn board_profiles(Option<&str>) -> Answer<Vec<BoardProfile>>;
        fn set_board_profiles(&[BoardProfile], Option<&str>) -> Answer<()>;
        fn last_config_warnings(&str) -> Answer<Vec<String>>;
        fn apply_board_config(&str) -> Answer<Vec<String>>;
        fn check_pending_changes(&GitPendingChangesInput) -> Answer<GitPendingChangesResult>;
        fn track_feature_used(&'static str);
        fn invalidate_project(&str);
        fn end_first_run();
        fn set_spawn_progress(&str, Option<&str>);
        fn set_pending_command_label(&str, &str);
        fn clear_pending_command_label(&str);
        fn show_workflow_refusal(&Task, &str);
    }
}

/// The app's texts of a drag, and whether the keyboard gave an item the focus.
pub struct Help(pub FocusWay);

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match &over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, element: &web_sys::Element) -> bool {
        self.0.was_by_keyboard(element)
    }
}
