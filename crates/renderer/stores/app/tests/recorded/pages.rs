//! The backlog, the dictation, the monitor and the Usage page.

use kangentic_shared_types::{
    BacklogDemoteInput, BacklogPromoteInput, BacklogTask, BacklogTaskCreateInput,
    BacklogTaskUpdateInput, MonitorSnapshot, Number, OrUnknown, Task, UsageCustomWindow,
    UsageDashboardStats, UsageDayDrill, UsageStatsScope, UsageTimePeriod,
};
use kangentic_ui_stores::backlog::{BacklogState, BacklogWindow};
use kangentic_ui_stores::dictation::{
    AnchorRect, DictationState, DictationTarget, DictationTargetKind, Element, GuestAnchor,
};
use kangentic_ui_stores::features::FeatureWindow;
use kangentic_ui_stores::monitor::{MonitorState, MonitorWindow};
use kangentic_ui_stores::usage_dashboard::{LoadStats, UsageDashboardWindow};
use kangentic_ui_stores::window::{Answer, InProject};
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, later, nothing, now, or_error, read, rows_since};
use crate::recorded;
use crate::stage::Stage;

pub fn act(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    act_on_backlog(stage, name, given)
        .or_else(|| act_on_dictation(stage, name, given))
        .or_else(|| act_on_monitor(stage, name, given))
        .or_else(|| act_on_usage(stage, name, given))
}

fn act_on_backlog(Stage { backlog, .. }: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    Some(match name {
        "backlog.loadBacklog" => later(backlog.load_backlog()),
        "backlog.createItem" => or_error(backlog.create_item(&given.at(0))),
        "backlog.updateItem" => or_error(backlog.update_item(&given.at(0))),
        "backlog.deleteItem" => or_error(backlog.delete_item(given.text(0))),
        "backlog.reorderItems" => later(backlog.reorder_items(given.at(0), given.maybe_text(1))),
        "backlog.bulkDelete" => or_error(backlog.bulk_delete(given.at(0))),
        "backlog.promoteItems" => or_error(backlog.promote_items(given.at(0), given.text(1))),
        "backlog.demoteTask" => {
            let project = if given.has(1) {
                InProject::Named(given.at(1))
            } else {
                InProject::Open
            };
            or_error(backlog.demote_task(&given.at(0), project))
        }
        "backlog.renameLabel" => or_error(backlog.rename_label(given.text(0), given.text(1))),
        "backlog.deleteLabel" => or_error(backlog.delete_label(given.text(0))),
        "backlog.toggleSelected" => {
            nothing(backlog.set(|state| state.toggle_selected(given.text(0))))
        }
        "backlog.selectAll" => {
            nothing(backlog.set(|state| state.select_all(&given.at::<Vec<String>>(0))))
        }
        "backlog.clearSelection" => nothing(backlog.set(BacklogState::clear_selection)),
        "backlog.toggleBacklogPriorityFilter" => {
            nothing(backlog.set(|state| state.toggle_priority_filter(given.at(0))))
        }
        "backlog.toggleBacklogLabelFilter" => {
            nothing(backlog.set(|state| state.toggle_label_filter(given.text(0))))
        }
        "backlog.clearBacklogFilters" => nothing(backlog.set(BacklogState::clear_filters)),
        _ => return None,
    })
}

pub fn backlog_rows(now: &BacklogState, before: &BacklogState, field: &str) -> Option<Value> {
    (field == "items").then(|| rows_since(&now.items, &before.items, |item| &item.id))
}

thread_local! {
    /// The one element of the scenarios. An element is only ever the same as itself.
    static ELEMENT: Element = Element::new("an element");
}

fn element(given: &Value) -> Option<Element> {
    let text = given.as_str()?;
    assert_eq!(text, "an element");
    Some(ELEMENT.with(Clone::clone))
}

fn target_of(given: &Value) -> DictationTarget {
    let flag = |key: &str| given[key].as_bool().unwrap_or_default();
    DictationTarget {
        session_id: read(given["sessionId"].clone()),
        kind: read::<Option<DictationTargetKind>>(given["kind"].clone()),
        element: element(&given["element"]),
        content_editable_element: element(&given["contentEditableElement"]),
        guest_anchor: element(&given["guestRect"]["webview"]).map(|webview| {
            let rect: AnchorRect = read(given["guestRect"]["rect"].clone());
            GuestAnchor { webview, rect }.into()
        }),
        will_submit: flag("willSubmit"),
        refusal: read(given["refusal"].clone()),
        concealed: flag("concealed"),
    }
}

fn act_on_dictation(
    Stage { dictation, .. }: &Stage,
    name: &str,
    given: &Arguments,
) -> Option<Gave> {
    Some(match name {
        "dictation.beginRecording" => {
            let target = target_of(&given.at(1));
            nothing(dictation.set(|state| state.begin_recording(given.text(0), target)))
        }
        "dictation.reveal" => nothing(dictation.set(DictationState::reveal)),
        "dictation.setPartial" => nothing(dictation.set(|state| state.set_partial(given.text(0)))),
        "dictation.setFinalizing" => nothing(dictation.set(DictationState::set_finalizing)),
        "dictation.setError" => nothing(dictation.set(|state| state.set_error(given.text(0)))),
        "dictation.setBusy" => nothing(dictation.set(|state| state.set_busy(given.text(0)))),
        "dictation.setBusyInOtherWindow" => {
            nothing(dictation.set(DictationState::set_busy_in_other_window))
        }
        "dictation.setModelProgress" => {
            nothing(dictation.set(|state| state.set_model_progress(given.at(0))))
        }
        "dictation.reset" => nothing(dictation.set(DictationState::reset)),
        _ => return None,
    })
}

fn act_on_monitor(
    Stage {
        monitor, reasons, ..
    }: &Stage,
    name: &str,
    given: &Arguments,
) -> Option<Gave> {
    Some(match name {
        "monitor.open" => nothing(monitor.open()),
        "monitor.close" => nothing(monitor.close()),
        "monitor.toggle" => nothing(monitor.toggle()),
        "monitor.attach" => later(monitor.attach()),
        "monitor.loadSnapshot" => later(monitor.load_snapshot()),
        "monitor.applySnapshot" => nothing(monitor.apply_snapshot(given.at(0))),
        "monitor.applyActivity" => {
            nothing(monitor.apply_activity(given.text(0), given.at(1), given.at(2)))
        }
        "monitor.applyPeeks" => nothing(monitor.set(|state| state.apply_peeks(&given.at(0)))),
        "monitor.setView" => nothing(monitor.set_view(|view| {
            let mut changed = json!(view);
            let patch: serde_json::Map<String, Value> = given.at(0);
            changed.as_object_mut().unwrap().extend(patch);
            *view = read(changed);
        })),
        "monitor.hydrateView" => {
            let saved: Option<serde_json::Map<String, Value>> = given.at(0);
            nothing(monitor.set(|state| state.hydrate_view(saved.as_ref())))
        }
        "monitor.reasonStart" => now(reasons.peek_reason_start(given.text(0), Some(&given.at(1)))),
        _ => return None,
    })
}

pub fn monitor_rows(now: &MonitorState, before: &MonitorState, field: &str) -> Option<Value> {
    (field == "rows").then(|| rows_since(&now.rows, &before.rows, |row| &row.session_id))
}

fn act_on_usage(
    Stage {
        usage_dashboard, ..
    }: &Stage,
    name: &str,
    given: &Arguments,
) -> Option<Gave> {
    Some(match name {
        "usageDashboard.open" => nothing(usage_dashboard.open()),
        "usageDashboard.close" => nothing(usage_dashboard.close()),
        "usageDashboard.toggle" => nothing(usage_dashboard.toggle()),
        "usageDashboard.setPeriod" => nothing(usage_dashboard.set_period(given.at(0))),
        "usageDashboard.setScopeKind" => nothing(usage_dashboard.set_scope_kind(given.at(0))),
        "usageDashboard.setViewedProject" => {
            nothing(usage_dashboard.set_viewed_project(given.maybe_text(0)))
        }
        "usageDashboard.setDrill" => nothing(usage_dashboard.set_drill(given.at(0))),
        "usageDashboard.setCustomWindow" => nothing(usage_dashboard.set_custom_window(given.at(0))),
        "usageDashboard.setMetric" => {
            nothing(usage_dashboard.set(|state| state.metric = given.at(0)))
        }
        "usageDashboard.onProjectSwitched" => nothing(usage_dashboard.on_project_switched()),
        "usageDashboard.prefetch" => nothing(usage_dashboard.prefetch()),
        "usageDashboard.loadDashboardStats" => {
            let options: Value = given.at(0);
            later(usage_dashboard.load_dashboard_stats(LoadStats {
                force: options["force"] == true,
                even_if_closed: options["evenIfClosed"] == true,
            }))
        }
        "usageDashboard.costKnown" => now(usage_dashboard.get().cost_known()),
        _ => return None,
    })
}

recorded! {
    backlog "backlog",
    dictation "dictation",
    monitor "monitor",
    usage_dashboard "usage-dashboard",
}

/// The values of `tests/unit/monitor-store.test.ts`. The original keeps the old key in the view as well, where
/// nothing reads it.
#[test]
fn the_old_name_of_live_only_still_counts() {
    let live_only = |saved: Value| {
        let mut state = MonitorState::default();
        state.hydrate_view(saved.as_object());
        state.view.live_only
    };
    assert!(live_only(json!({ "hideIdle": true })));
    assert!(!live_only(json!({ "liveOnly": false, "hideIdle": true })));
}

impl BacklogWindow for FakeWindow {
    fn list_backlog(&self) -> Answer<Vec<BacklogTask>> {
        self.call("backlog.list", Vec::new())
    }

    fn create_backlog_task(&self, input: &BacklogTaskCreateInput) -> Answer<BacklogTask> {
        self.call("backlog.create", vec![json!(input)])
    }

    fn update_backlog_task(&self, input: &BacklogTaskUpdateInput) -> Answer<BacklogTask> {
        self.call("backlog.update", vec![json!(input)])
    }

    fn delete_backlog_task(&self, id: &str) -> Answer<()> {
        self.call("backlog.delete", vec![json!(id)])
    }

    fn reorder_backlog(&self, ids: &[String], moved_id: Option<&str>) -> Answer<()> {
        self.call("backlog.reorder", vec![json!(ids), json!(moved_id)])
    }

    fn delete_backlog_tasks(&self, ids: &[String]) -> Answer<()> {
        self.call("backlog.bulkDelete", vec![json!(ids)])
    }

    fn promote_backlog_tasks(&self, input: &BacklogPromoteInput) -> Answer<Vec<Task>> {
        self.call("backlog.promote", vec![json!(input)])
    }

    fn demote_task(
        &self,
        input: &BacklogDemoteInput,
        project_id: Option<&str>,
    ) -> Answer<BacklogTask> {
        self.call_with_null("backlog.demote", vec![json!(input), json!(project_id)])
    }

    fn rename_label(&self, old_name: &str, new_name: &str) -> Answer<Number> {
        self.call(
            "backlog.renameLabel",
            vec![json!(old_name), json!(new_name)],
        )
    }

    fn delete_label(&self, name: &str) -> Answer<Number> {
        self.call("backlog.deleteLabel", vec![json!(name)])
    }
}

impl FeatureWindow for FakeWindow {
    fn track_feature_used(&self, feature: &'static str) {
        drop(self.call::<()>("analytics.trackFeatureUsed", vec![json!(feature)]));
    }
}

impl MonitorWindow for FakeWindow {
    fn monitor_snapshot(&self) -> Answer<MonitorSnapshot> {
        self.call("monitor.getSnapshot", Vec::new())
    }

    fn subscribe_monitor(&self) -> Answer<MonitorSnapshot> {
        self.call("monitor.subscribe", Vec::new())
    }

    fn unsubscribe_monitor(&self) -> Answer<()> {
        self.call("monitor.unsubscribe", Vec::new())
    }

    fn set_timer(&self, delay_ms: u32, ring: Box<dyn FnOnce()>) -> u64 {
        self.start_timer(delay_ms, ring)
    }

    fn clear_timer(&self, timer: u64) {
        self.stop_timer(timer);
    }
}

impl UsageDashboardWindow for FakeWindow {
    fn dashboard_stats(
        &self,
        scope: &UsageStatsScope,
        period: &OrUnknown<UsageTimePeriod>,
        drill: Option<UsageDayDrill>,
        custom_window: Option<UsageCustomWindow>,
    ) -> Answer<UsageDashboardStats> {
        let arguments = vec![
            json!(scope),
            json!(period),
            json!(drill),
            json!(custom_window),
        ];
        self.call_with_null("usage.getDashboardStats", arguments)
    }
}
