//! Tells when a provider emptied a usage window early, which no report says by itself.
//!
//! Each window has a generation, a count of its resets. A report whose number fell far below what was known
//! for the same window opens the next one.

use std::collections::HashMap;

use kangentic_shared_domain::agent::rate_limit_window_key;
use kangentic_shared_types::{
    Number, RATE_LIMIT_RESET_EPSILON_SECONDS, RateLimitWindow, SessionUsage,
};

/// A number has to fall by more than this to be a reset. Reports of several sessions differ by less.
pub const RATE_LIMIT_RESET_MIN_DROP_POINTS: f64 = 5.0;

/// Marks each usage window with the agent, and the account when there is one, that reported it.
#[must_use]
pub fn with_rate_limit_agent(
    mut usage: SessionUsage,
    agent_name: Option<&str>,
    account_id: Option<&str>,
) -> SessionUsage {
    mark_rate_limits(usage.rate_limits.as_deref_mut(), agent_name, account_id);
    usage
}

/// The same for the windows of a partial report.
pub fn mark_rate_limits(
    windows: Option<&mut [RateLimitWindow]>,
    agent_name: Option<&str>,
    account_id: Option<&str>,
) {
    let Some(agent_name) = agent_name.filter(|name| !name.is_empty()) else {
        return;
    };
    for window in windows.into_iter().flatten() {
        window.agent = Some(agent_name.to_owned());
        if let Some(account_id) = account_id.filter(|id| !id.is_empty()) {
            window.account_id = Some(account_id.to_owned());
        }
    }
}

/// The key of the window across accounts.
pub(crate) fn window_key(window: &RateLimitWindow) -> String {
    rate_limit_window_key(&window.id, window.account_id.as_deref())
}

/// Whether two reports are about one span of time. The reset time of a span varies a little by report.
#[must_use]
pub fn is_same_rate_limit_window(first_resets_at: Number, second_resets_at: Number) -> bool {
    let apart = Number::new((first_resets_at - second_resets_at).get().abs());
    first_resets_at > 0.0 && second_resets_at > 0.0 && apart <= RATE_LIMIT_RESET_EPSILON_SECONDS
}

#[derive(Debug, Clone, Copy)]
struct Report {
    used_percentage: Number,
    resets_at: Number,
    generation: Number,
}

impl Report {
    fn is_repeated_by(&self, window: &RateLimitWindow) -> bool {
        self.used_percentage == window.used_percentage
            && (self.resets_at == window.resets_at
                || is_same_rate_limit_window(self.resets_at, window.resets_at))
    }
}

/// The highest number known in a window's current generation.
#[derive(Debug, Clone, Copy)]
struct HighWater {
    used_percentage: Number,
    resets_at: Number,
}

/// One ledger for all sessions.
#[derive(Debug, Default)]
pub struct RateLimitLedger {
    generations: HashMap<String, Number>,
    highest: HashMap<String, HighWater>,
    reports: HashMap<String, HashMap<String, Report>>,
}

impl RateLimitLedger {
    /// The windows of one report, each with its generation.
    pub fn stamp(
        &mut self,
        session_id: &str,
        windows: Vec<RateLimitWindow>,
    ) -> Vec<RateLimitWindow> {
        let stamp = |mut window: RateLimitWindow| {
            window.generation = Some(self.observe(session_id, &window));
            window
        };
        windows.into_iter().map(stamp).collect()
    }

    #[must_use]
    pub fn current_generation(&self, window_key: &str) -> Number {
        self.generations
            .get(window_key)
            .copied()
            .unwrap_or(Number::ZERO)
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.reports.remove(session_id);
    }

    fn observe(&mut self, session_id: &str, window: &RateLimitWindow) -> Number {
        let key = window_key(window);
        let current = self.current_generation(&key);
        let previous = self
            .reports
            .get(session_id)
            .and_then(|reports| reports.get(&key))
            .copied();
        let generation = match previous {
            Some(previous) if previous.is_repeated_by(window) => previous.generation,
            _ if self.is_reset(session_id, &key, previous, window, current) => {
                let next = current + Number::new(1.0);
                self.generations.insert(key.clone(), next);
                next
            }
            _ => current,
        };
        let report = Report {
            used_percentage: window.used_percentage,
            resets_at: window.resets_at,
            generation,
        };
        self.reports
            .entry(session_id.to_owned())
            .or_default()
            .insert(key.clone(), report);
        self.record_highest(key, window, generation, generation > current);
        generation
    }

    fn record_highest(
        &mut self,
        key: String,
        window: &RateLimitWindow,
        generation: Number,
        opened: bool,
    ) {
        if window.resets_at <= 0.0 || generation != self.current_generation(&key) {
            return;
        }
        let reported = HighWater {
            used_percentage: window.used_percentage,
            resets_at: window.resets_at,
        };
        match self.highest.get_mut(&key) {
            Some(highest)
                if !opened
                    && window.resets_at - highest.resets_at <= RATE_LIMIT_RESET_EPSILON_SECONDS =>
            {
                if is_same_rate_limit_window(highest.resets_at, window.resets_at)
                    && window.used_percentage > highest.used_percentage
                {
                    highest.used_percentage = window.used_percentage;
                }
            }
            _ => {
                self.highest.insert(key, reported);
            }
        }
    }

    /// A session is compared with its own last report. One that reports for the first time is compared with
    /// the highest number the others had, or had left behind.
    fn is_reset(
        &self,
        session_id: &str,
        key: &str,
        previous: Option<Report>,
        window: &RateLimitWindow,
        current: Number,
    ) -> bool {
        let is_current = |report: &Report| {
            report.generation == current
                && is_same_rate_limit_window(report.resets_at, window.resets_at)
        };
        let fell_from = |known: Number| {
            (known - window.used_percentage).get() > RATE_LIMIT_RESET_MIN_DROP_POINTS
        };
        if let Some(previous) = previous {
            return is_current(&previous) && fell_from(previous.used_percentage);
        }
        let others = self
            .reports
            .iter()
            .filter(|(other_id, _)| *other_id != session_id)
            .filter_map(|(_, reports)| reports.get(key))
            .filter(|report| is_current(report))
            .map(|report| report.used_percentage);
        let left_behind = self
            .highest
            .get(key)
            .filter(|highest| is_same_rate_limit_window(highest.resets_at, window.resets_at))
            .map(|highest| highest.used_percentage);
        others.chain(left_behind).any(fell_from)
    }
}
