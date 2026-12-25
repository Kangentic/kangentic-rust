//! Which part of the app shows a task, answered by the page itself.
//!
//! In the original the main process answers it for all windows (`task-detail-ownership.ts`). The core has no such
//! answer yet, and without one no card opens. The port has one window, so its page can say it by the same rule.
//! `join-core` connects the real one, and then this file goes.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::Promise;
use kangentic_artifact_viewer::bridge::messages::task_detail_ownership::{
    OnCloseHere, OnOpenHere, RequestOpen, SyncOwned,
};
use kangentic_core_link::{Failure, Request, TerminalId};
use kangentic_shared_types::{
    Number, TaskDetailDestination, TaskDetailHost, TaskDetailOwner, TaskDetailOwnershipSyncOwnedEntry,
};
use kangentic_ui_kit::link::{Answer, CoreLink, Following, Joined, RawUpdate, TerminalUpdate};
use kangentic_ui_stores_board::screen::Screens;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;

use super::heard::CorePushes;

/// The way to the core, but for who shows a task.
pub struct OnlyWindow {
    pub core: Rc<dyn CoreLink>,
    pub shown: Rc<ShownTasks>,
}

struct Shown {
    project_id: String,
    task_id: String,
    host: TaskDetailHost,
}

/// `DetailOwnerRegistry`, for the one window there is.
pub struct ShownTasks {
    list: RefCell<Vec<Shown>>,
    pushes: Rc<CorePushes>,
    screens: Screens,
}

fn owner(host: TaskDetailHost) -> TaskDetailOwner {
    TaskDetailOwner {
        web_contents_id: Number::from(1),
        host,
    }
}

impl ShownTasks {
    pub fn new(pushes: Rc<CorePushes>, screens: Screens) -> Self {
        Self {
            list: RefCell::default(),
            pushes,
            screens,
        }
    }

    fn host_of(&self, project_id: &str, task_id: &str) -> Option<TaskDetailHost> {
        let list = self.list.borrow();
        let mut found = list
            .iter()
            .filter(|shown| shown.project_id == project_id && shown.task_id == task_id);
        found.next().map(|shown| shown.host)
    }

    fn close(&self, project_id: String, task_id: String, host: TaskDetailHost) {
        self.pushes.tell(&OnCloseHere {
            project_id,
            task_id,
            host,
        });
    }

    /// `resolveOpen`. It changes nothing here: what shows the task says so with `sync_owned`.
    fn request_open(&self, asked: RequestOpen) -> TaskDetailDestination {
        let RequestOpen {
            project_id,
            task_id,
            host,
        } = asked;
        let shown_by = self.host_of(&project_id, &task_id);
        let stays = |shown_by: &TaskDetailHost| *shown_by == host || *shown_by == TaskDetailHost::TaskPopOut;
        if let Some(shown_by) = shown_by.filter(stays) {
            return TaskDetailDestination::FocusedExisting {
                owner: owner(shown_by),
            };
        }
        if let Some(previous) = shown_by {
            self.close(project_id.clone(), task_id.clone(), previous);
        }
        self.pushes.tell(&OnOpenHere {
            project_id,
            task_id,
            host,
        });
        TaskDetailDestination::OpenHere {
            owner: owner(host),
            closed_elsewhere: shown_by.map(owner),
        }
    }

    /// `syncOwned`: `entries` is everything `host` shows.
    fn sync_owned(&self, SyncOwned { host, entries }: SyncOwned) {
        self.list.borrow_mut().retain(|shown| {
            let is_shown = |entry: &TaskDetailOwnershipSyncOwnedEntry| {
                entry.project_id == shown.project_id && entry.task_id == shown.task_id
            };
            shown.host != host || entries.iter().any(is_shown)
        });
        for TaskDetailOwnershipSyncOwnedEntry { project_id, task_id } in entries {
            let previous = self.host_of(&project_id, &task_id);
            if previous == Some(host) {
                continue;
            }
            let mut list = self.list.borrow_mut();
            list.retain(|shown| shown.project_id != project_id || shown.task_id != task_id);
            list.push(Shown {
                project_id: project_id.clone(),
                task_id: task_id.clone(),
                host,
            });
            drop(list);
            if let Some(previous) = previous {
                self.close(project_id, task_id, previous);
            }
        }
    }

    /// Answers as a main process does: later, and after what it tells the page by itself.
    fn answer<R: Request + DeserializeOwned>(
        self: &Rc<Self>,
        params: Value,
        answer: impl FnOnce(&Self, R) -> R::Answer + 'static,
    ) -> Answer
    where
        R::Answer: Serialize,
    {
        let shown = Rc::clone(self);
        Box::pin(async move {
            // A promise that is kept already cannot fail.
            let _ = JsFuture::from(Promise::resolve(&JsValue::UNDEFINED)).await;
            let unreadable = |error: serde_json::Error| Failure::new("LinkError", error.to_string());
            let asked = serde_json::from_value(params).map_err(unreadable)?;
            let _here = shown.screens.enter();
            serde_json::to_value(answer(&shown, asked)).map_err(unreadable)
        })
    }
}

impl CoreLink for OnlyWindow {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        match name {
            RequestOpen::NAME => self.shown.answer(params, ShownTasks::request_open),
            SyncOwned::NAME => self.shown.answer(params, ShownTasks::sync_owned),
            _ => self.core.request(name, params),
        }
    }

    fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        self.core.follow(topic, hear)
    }

    fn join(&self, terminal: TerminalId, hear: Box<dyn FnMut(TerminalUpdate)>) -> Joined {
        self.core.join(terminal, hear)
    }
}
