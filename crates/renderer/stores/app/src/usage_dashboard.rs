//! The Usage page: which numbers it shows, and the ones it showed before: `usage-dashboard-store.ts`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared as SharedWork};
use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;
use kangentic_shared_types::{
    ConfigPatch, OrUnknown, UsageCustomWindow, UsageDashboardStats, UsageDayDrill, UsageStatsScope,
    UsageStatsScopeKind, UsageTimePeriod,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::config::{ConfigWindow, Configs};
use crate::features::FeatureWindow;
use crate::handle::{handle, state};
use crate::window::Answer;
use crate::{ById, Running, Shared, Subscription};

/// How long numbers count as fresh.
const STALE_MS: i64 = 15_000;
/// How many payloads the page keeps.
const MAX_CACHE_ENTRIES: usize = 20;
/// How long after one early read the next may come.
const PREFETCH_THROTTLE_MS: i64 = 5_000;

/// What the Usage page needs besides [`ConfigWindow`] and [`FeatureWindow`].
pub trait UsageDashboardWindow: ConfigWindow + FeatureWindow {
    /// `usage.getDashboardStats`
    fn dashboard_stats(
        &self,
        scope: &UsageStatsScope,
        period: &OrUnknown<UsageTimePeriod>,
        drill: Option<UsageDayDrill>,
        custom_window: Option<UsageCustomWindow>,
    ) -> Answer<UsageDashboardStats>;
}

/// What the charts count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UsageMetricMode {
    #[default]
    Cost,
    Tokens,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardCacheEntry {
    pub payload: Shared<UsageDashboardStats>,
    /// Milliseconds since 1970.
    pub fetched_at: i64,
}

state! {
    /// The Usage page.
    UsageDashboardState,
    /// The parts of [`UsageDashboardState`].
    UsageDashboardField {
        stats_open: bool = StatsOpen "statsOpen",
        period: OrUnknown<UsageTimePeriod> = Period "period" or UsageTimePeriod::Live.into(),
        scope_kind: OrUnknown<UsageStatsScopeKind> = ScopeKind "scopeKind" or UsageStatsScopeKind::Project.into(),
        /// The project picked on the page. `None` follows the open one.
        viewed_project_id: Option<String> = ViewedProjectId "viewedProjectId",
        /// The day a click on a chart picked.
        drill: Option<UsageDayDrill> = Drill "drill",
        custom_window: Option<UsageCustomWindow> = CustomWindow "customWindow",
        metric: UsageMetricMode = Metric "metric",
        /// Whether the person chose something, after which the settings no longer change the page.
        user_touched: bool = UserTouched "userTouched",
        /// The numbers by [`dashboard_cache_key`], the first read ones first.
        cache: ById<DashboardCacheEntry> = Cache "cache",
        active_key: Option<String> = ActiveKey "activeKey",
        /// Whether there is nothing to show yet.
        loading: bool = Loading "loading",
        refreshing: bool = Refreshing "refreshing",
        error: Option<String> = Error "error",
        index_restarting: bool = IndexRestarting "indexRestarting",
    }
}

/// The name of what the page shows, for the numbers it keeps.
#[must_use]
pub fn dashboard_cache_key(
    scope: &UsageStatsScope,
    period: &OrUnknown<UsageTimePeriod>,
    drill: Option<UsageDayDrill>,
    custom_window: Option<UsageCustomWindow>,
) -> String {
    let (kind, project_id) = match scope {
        UsageStatsScope::Project { project_id } => ("project", project_id.as_str()),
        UsageStatsScope::All => ("all", "all"),
    };
    let day = drill.map_or_else(|| "base".to_owned(), |drill| drill.day_start_ms.to_string());
    let window = custom_window.map_or_else(
        || "full".to_owned(),
        |window| format!("{}-{}", window.since_ms, window.until_ms),
    );
    format!("{kind}:{project_id}:{period}:{day}:{window}")
}

/// Whether the numbers on screen have a cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CostKnown {
    Known,
    Unknown,
    /// Nothing was read yet.
    Awaiting,
}

impl UsageDashboardState {
    /// Whether a cost can be shown. While the numbers load, the newest ones read before say it.
    #[must_use]
    pub fn cost_known(&self) -> CostKnown {
        let active = self.active_key.as_ref().and_then(|key| self.cache.get(key));
        if active.is_none() && self.error.as_ref().is_some_and(|error| !error.is_empty()) {
            return CostKnown::Unknown;
        }
        let newest = || {
            self.cache.values().reduce(|newest, entry| {
                if entry.fetched_at > newest.fetched_at {
                    entry
                } else {
                    newest
                }
            })
        };
        match active.or_else(newest) {
            None => CostKnown::Awaiting,
            Some(entry) if entry.payload.kpis.cost_known => CostKnown::Known,
            Some(_) => CostKnown::Unknown,
        }
    }

    fn keep(&mut self, key: &str, entry: DashboardCacheEntry) {
        self.cache.change(|cache| {
            cache.insert(key.to_owned(), entry);
            while cache.len() > MAX_CACHE_ENTRIES {
                cache.shift_remove_index(0);
            }
        });
    }

    fn end_load(&mut self) {
        self.loading = false;
        self.refreshing = false;
        self.error = None;
        self.index_restarting = false;
    }
}

/// How to read the numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadStats {
    /// Reads fresh numbers again too.
    pub force: bool,
    pub even_if_closed: bool,
}

type Fetch = SharedWork<LocalBoxFuture<'static, ()>>;

/// What the page remembers besides its state.
#[derive(Default)]
struct Memory {
    in_flight: RefCell<HashMap<String, Fetch>>,
    last_prefetch_at: Cell<i64>,
}

handle! {
    /// The Usage page, which starts with the period and the scope of the settings.
    UsageDashboard: UsageDashboardState, UsageDashboardField, UsageDashboardWindow, Memory, Configs
}

impl UsageDashboard {
    /// Has the period and the scope follow the settings until the person chooses, for as long as what comes
    /// back is held. Whoever starts the app calls it once.
    #[must_use = "dropping it ends the subscription"]
    pub fn follow_settings(&self) -> Subscription {
        let this = self.clone();
        self.others().store().subscribe(move |settings, _| {
            let state = this.get();
            let (period, scope_kind) = (
                &settings.config.usage_stats_period,
                &settings.config.usage_stats_scope,
            );
            if state.user_touched || (*period == state.period && *scope_kind == state.scope_kind) {
                return;
            }
            this.set(|state| {
                state.period = period.clone();
                state.scope_kind = scope_kind.clone();
            });
            if state.stats_open {
                this.reload();
            }
        })
    }

    pub fn open(&self) {
        if self.get().stats_open {
            return;
        }
        self.set(|state| state.stats_open = true);
        self.window().track_feature_used("usage_dashboard");
        self.reload();
    }

    pub fn close(&self) {
        self.set(|state| state.stats_open = false);
    }

    pub fn toggle(&self) {
        if self.get().stats_open {
            self.close();
        } else {
            self.open();
        }
    }

    fn reload(&self) {
        drop(self.load_dashboard_stats(LoadStats::default()));
    }

    fn save(&self, key: &str, value: Value) {
        let patch = ConfigPatch(Map::from_iter([(key.to_owned(), value)]));
        drop(self.window().set_config(&patch));
    }

    pub fn set_period(&self, period: UsageTimePeriod) {
        let state = self.get();
        if state.period == period && state.drill.is_none() && state.custom_window.is_none() {
            return;
        }
        self.set(|state| {
            state.period = period.into();
            state.drill = None;
            state.custom_window = None;
            state.user_touched = true;
        });
        self.save("usageStatsPeriod", json!(period));
        self.reload();
    }

    pub fn set_scope_kind(&self, kind: UsageStatsScopeKind) {
        if self.get().scope_kind == kind {
            return;
        }
        self.set(|state| {
            state.scope_kind = kind.into();
            state.user_touched = true;
        });
        self.save("usageStatsScope", json!(kind));
        self.reload();
    }

    /// Shows one project's numbers. The open one is followed from then on.
    pub fn set_viewed_project(&self, project_id: Option<&str>) {
        let viewed = project_id.map(str::to_owned);
        let viewed = viewed.filter(|id| Some(id) != self.window().current_project_id().as_ref());
        self.set(|state| {
            state.scope_kind = UsageStatsScopeKind::Project.into();
            state.viewed_project_id = viewed;
            state.user_touched = true;
        });
        self.save("usageStatsScope", json!(UsageStatsScopeKind::Project));
        self.reload();
    }

    pub fn set_drill(&self, drill: Option<UsageDayDrill>) {
        self.set(|state| state.drill = drill);
        self.reload();
    }

    pub fn set_custom_window(&self, custom_window: Option<UsageCustomWindow>) {
        self.set(|state| {
            state.custom_window = custom_window;
            state.drill = None;
            state.user_touched = true;
        });
        self.reload();
    }

    pub fn on_project_switched(&self) {
        self.set(|state| {
            state.viewed_project_id = None;
            state.drill = None;
            state.custom_window = None;
        });
        drop(self.load_dashboard_stats(LoadStats {
            force: true,
            even_if_closed: false,
        }));
    }

    /// Reads the numbers before the page opens, when somebody points at its button.
    pub fn prefetch(&self) {
        let now = self.window().now();
        let last = &self.0.memory.last_prefetch_at;
        if now - last.get() < PREFETCH_THROTTLE_MS {
            return;
        }
        last.set(now);
        drop(self.load_dashboard_stats(LoadStats {
            force: false,
            even_if_closed: true,
        }));
    }

    /// The numbers the page is on: of one project, or of all when no project is open.
    fn scope(&self, state: &UsageDashboardState) -> UsageStatsScope {
        let not_empty = |id: &String| !id.is_empty();
        let viewed = state.viewed_project_id.clone();
        let project_id = viewed.or_else(|| self.window().current_project_id());
        match project_id.filter(not_empty) {
            Some(project_id) if state.scope_kind == UsageStatsScopeKind::Project => {
                UsageStatsScope::Project { project_id }
            }
            _ => UsageStatsScope::All,
        }
    }

    /// Reads the numbers the page is on, unless it has fresh ones. The old ones stay on screen meanwhile.
    pub fn load_dashboard_stats(&self, options: LoadStats) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let state = this.get();
            if !state.stats_open && !options.even_if_closed {
                return;
            }
            let scope = this.scope(&state);
            let key = dashboard_cache_key(&scope, &state.period, state.drill, state.custom_window);
            let fetched_at = state.cache.get(&key).map(|entry| entry.fetched_at);
            this.set(|state| {
                if state.active_key.as_ref() != Some(&key) {
                    state.index_restarting = false;
                    state.active_key = Some(key.clone());
                }
                state.loading = fetched_at.is_none();
                state.refreshing = fetched_at.is_some();
                state.error = None;
            });
            let is_fresh = fetched_at.is_some_and(|at| this.window().now() - at < STALE_MS);
            if is_fresh && !options.force {
                this.set(|state| {
                    state.loading = false;
                    state.refreshing = false;
                });
                return;
            }
            let under_way = this.0.memory.in_flight.borrow().get(&key).cloned();
            if let Some(fetch) = under_way {
                return fetch.await;
            }
            let answer = this.window().dashboard_stats(
                &scope,
                &state.period,
                state.drill,
                state.custom_window,
            );
            let fetch = this
                .clone()
                .fetch(key.clone(), answer)
                .boxed_local()
                .shared();
            this.0
                .memory
                .in_flight
                .borrow_mut()
                .insert(key, fetch.clone());
            fetch.await;
        })
    }

    async fn fetch(self, key: String, answer: Answer<UsageDashboardStats>) {
        let answer = answer.await;
        let now = self.window().now();
        self.set(|state| {
            let is_shown = state.active_key.as_ref() == Some(&key);
            let mut message = None;
            let mut restarting = false;
            match answer {
                Ok(payload) if payload.index_restarting == Some(true) => restarting = true,
                Ok(payload) => {
                    let payload = Shared::new(payload);
                    let fetched_at = now;
                    state.keep(
                        &key,
                        DashboardCacheEntry {
                            payload,
                            fetched_at,
                        },
                    );
                }
                Err(error) => message = Some(rejection_message(&error).to_owned()),
            }
            if is_shown {
                state.end_load();
                state.error = message;
                state.index_restarting = restarting;
            }
        });
        self.0.memory.in_flight.borrow_mut().remove(&key);
    }
}
