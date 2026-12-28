//! The sessions of every project on one page: `monitor-store.ts`.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared as SharedWork};
use indexmap::{IndexMap, IndexSet};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ActivityReason, ActivityState, AppConfig, ConfigPatch, MonitorGroupBy, MonitorLayout,
    MonitorSessionRow, MonitorSnapshot, MonitorSort, MonitorView, OrUnknown,
};
use kangentic_ui_utils_board::activity_reason_start::ReasonStarts;
use serde_json::{Map, Value, json};

use crate::config::ConfigWindow;
use crate::features::FeatureWindow;
use crate::handle::{Latest, handle, state};
use crate::monitor_rows::reconcile_monitor_rows;
use crate::window::Answer;
use crate::{Rows, Running, Shared};

/// How long the view stays unchanged before it is saved.
const VIEW_PERSIST_DEBOUNCE_MS: u32 = 400;

/// What the monitor needs besides [`ConfigWindow`] and [`FeatureWindow`].
pub trait MonitorWindow: ConfigWindow + FeatureWindow {
    /// `monitor.getSnapshot`
    fn monitor_snapshot(&self) -> Answer<MonitorSnapshot>;
    /// `monitor.subscribe`: a snapshot now, and a push whenever it changes.
    fn subscribe_monitor(&self) -> Answer<MonitorSnapshot>;
    /// `monitor.unsubscribe`
    fn unsubscribe_monitor(&self) -> Answer<()>;

    /// Runs `ring` after `delay_ms`, once, and gives back what [`Self::clear_timer`] takes.
    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64;
    fn clear_timer(&self, timer: u64);
}

fn default_view() -> MonitorView {
    AppConfig::default().monitor
}

state! {
    /// The monitor's page.
    MonitorState,
    /// The parts of [`MonitorState`].
    MonitorField {
        monitor_open: bool = MonitorOpen "monitorOpen",
        rows: Rows<MonitorSessionRow> = Rows "rows",
        /// Counts the snapshots that changed the rows. What a task's window shows is read again then.
        snapshot_generation: u64 = SnapshotGeneration "snapshotGeneration",
        loading: bool = Loading "loading",
        loaded: bool = Loaded "loaded",
        view: Shared<MonitorView> = View "view" or default_view().into(),
    }
}

/// The saved text when the setting still has it.
fn known<T>(saved: &Map<String, Value>, key: &str) -> Option<OrUnknown<T>>
where
    T: Copy,
    OrUnknown<T>: serde::de::DeserializeOwned,
{
    let value: OrUnknown<T> = serde_json::from_value(saved.get(key)?.clone()).ok()?;
    matches!(value, OrUnknown::Known(_)).then_some(value)
}

impl MonitorState {
    /// Takes the saved view in. An older version may have written it, so `saved` is the setting as the file
    /// has it.
    pub fn hydrate_view(&mut self, saved: Option<&Map<String, Value>>) {
        let empty = Map::new();
        let saved = saved.unwrap_or(&empty);
        let defaults = default_view();
        let flag = |key: &str| saved.get(key).and_then(Value::as_bool);
        let layout = if saved.get("layout").and_then(Value::as_str) == Some("compact") {
            Some(MonitorLayout::List.into())
        } else {
            known::<MonitorLayout>(saved, "layout")
        };
        let projects: IndexSet<String> = saved
            .get("projectFilter")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        self.view = Shared::new(MonitorView {
            layout: layout.unwrap_or(defaults.layout),
            group_by: known::<MonitorGroupBy>(saved, "groupBy").unwrap_or(defaults.group_by),
            sort: known::<MonitorSort>(saved, "sort").unwrap_or(defaults.sort),
            live_only: flag("liveOnly")
                .or_else(|| flag("hideIdle"))
                .unwrap_or(defaults.live_only),
            project_filter: projects.into_iter().collect(),
            // No control writes it, so a saved one would hide rows for good.
            state_filter: Vec::new(),
            text_filter: saved
                .get("textFilter")
                .and_then(Value::as_str)
                .unwrap_or(&defaults.text_filter)
                .to_owned(),
        });
    }

    /// Puts the last lines of some terminals in their rows.
    pub fn apply_peeks(&mut self, peeks: &IndexMap<String, Vec<String>>) {
        let new: Vec<(usize, &Vec<String>)> = peeks
            .iter()
            .filter_map(|(session_id, lines)| Some((self.place_of(session_id)?, lines)))
            .filter(|(place, lines)| self.rows[*place].output_peek != **lines)
            .collect();
        if new.is_empty() {
            return;
        }
        self.rows.change(|rows| {
            for (place, lines) in new {
                rows[place].change(|row| row.output_peek.clone_from(lines));
            }
        });
    }

    fn place_of(&self, session_id: &str) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| row.session_id == session_id)
    }
}

type Fetch = SharedWork<LocalBoxFuture<'static, ()>>;

/// What the monitor remembers besides its state.
#[derive(Default)]
struct Memory {
    fetches: Latest,
    in_flight: RefCell<Option<Fetch>>,
    persist_timer: Cell<Option<u64>>,
}

handle! {
    /// The monitor. It shares with the board since when each session has its reason.
    Monitor: MonitorState, MonitorField, MonitorWindow, Memory, Rc<ReasonStarts>
}

impl Monitor {
    pub fn open(&self) {
        self.set(|state| state.monitor_open = true);
        self.window().track_feature_used("agent_monitor");
        drop(self.attach());
    }

    pub fn close(&self) {
        self.set(|state| state.monitor_open = false);
        self.detach();
    }

    pub fn toggle(&self) {
        if self.get().monitor_open {
            self.close();
        } else {
            self.open();
        }
    }

    /// Asks for the pushes, and takes in the snapshot that comes with the answer.
    pub fn attach(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let call = this.begin_fetch();
            let snapshot = this.window().subscribe_monitor().await;
            this.end_fetch(call, snapshot, "subscribe");
        })
    }

    pub fn detach(&self) {
        drop(self.window().unsubscribe_monitor());
    }

    /// Reads a snapshot. A call while one is read ends with it.
    pub fn load_snapshot(&self) -> Running<()> {
        let under_way = self.0.memory.in_flight.borrow().clone();
        if let Some(fetch) = under_way {
            return self.start(fetch);
        }
        let this = self.clone();
        let fetch = async move {
            let call = this.begin_fetch();
            let snapshot = this.window().monitor_snapshot().await;
            this.end_fetch(call, snapshot, "snapshot");
            this.0.memory.in_flight.replace(None);
        };
        let fetch = fetch.boxed_local().shared();
        self.0.memory.in_flight.replace(Some(fetch.clone()));
        self.start(fetch)
    }

    fn begin_fetch(&self) -> u64 {
        let call = self.0.memory.fetches.next();
        self.set(|state| state.loading |= !state.loaded);
        call
    }

    /// Takes a snapshot in unless a newer one was asked for meanwhile.
    fn end_fetch(
        &self,
        call: u64,
        snapshot: Result<MonitorSnapshot, CaughtError>,
        operation: &'static str,
    ) {
        match snapshot {
            Ok(snapshot) if self.0.memory.fetches.is(call) => self.apply_snapshot(snapshot),
            Ok(_) => {}
            Err(error) => self.window().report_failure("monitor", operation, &error),
        }
        self.set(|state| state.loading = false);
    }

    pub fn apply_snapshot(&self, snapshot: MonitorSnapshot) {
        let (reasons, now) = (self.others(), self.window().now());
        for row in &snapshot.rows {
            reasons.note_reason_start(&row.session_id, row.activity_reason.as_ref(), now);
        }
        let present: HashSet<&str> = snapshot
            .rows
            .iter()
            .map(|row| row.session_id.as_str())
            .collect();
        let before = self.get();
        let gone = before.rows.iter().map(|row| row.session_id.as_str());
        reasons.forget_reason_starts(gone.filter(|session_id| !present.contains(session_id)));
        self.set(|state| {
            let rows = reconcile_monitor_rows(&state.rows, snapshot.rows);
            if rows != state.rows || !state.loaded {
                state.rows = rows;
                state.loaded = true;
                state.snapshot_generation += 1;
            }
        });
        self.drop_gone_projects_from_filter();
    }

    /// A project with no session any more leaves the filter, because the menu could not take it out. With no
    /// session at all, the filter stays for the next one.
    fn drop_gone_projects_from_filter(&self) {
        let state = self.get();
        if state.rows.is_empty() {
            return;
        }
        let present: HashSet<&str> = state
            .rows
            .iter()
            .map(|row| row.project_id.as_str())
            .collect();
        let filter = &state.view.project_filter;
        if !filter
            .iter()
            .all(|project_id| present.contains(project_id.as_str()))
        {
            self.set_view(|view| {
                view.project_filter
                    .retain(|project_id| present.contains(project_id.as_str()));
            });
        }
    }

    pub fn apply_activity(
        &self,
        session_id: &str,
        activity: ActivityState,
        reason: Option<ActivityReason>,
    ) {
        let Some(place) = self.get().place_of(session_id) else {
            return;
        };
        self.others()
            .note_reason_start(session_id, reason.as_ref(), self.window().now());
        self.set(|state| {
            state.rows.change(|rows| {
                rows[place].change(|row| {
                    row.activity = Some(activity);
                    row.activity_reason = reason;
                });
            });
        });
    }

    /// Changes the view, and saves it once it stays unchanged for a moment.
    pub fn set_view(&self, change: impl FnOnce(&mut MonitorView)) {
        self.set(|state| state.view.change(change));
        let timer = &self.0.memory.persist_timer;
        if let Some(earlier) = timer.take() {
            self.window().clear_timer(earlier);
        }
        let (this, view) = (self.clone(), self.get().view.clone());
        let save = move || {
            this.0.memory.persist_timer.set(None);
            let patch = ConfigPatch(Map::from_iter([("monitor".to_owned(), json!(view))]));
            drop(this.window().set_config(&patch));
        };
        timer.set(Some(
            self.window()
                .set_timer(VIEW_PERSIST_DEBOUNCE_MS, Box::new(save)),
        ));
    }
}
