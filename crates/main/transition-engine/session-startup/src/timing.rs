//! Logs how long a pass over a project's tasks took, in a development build.

use kangentic_agent_common::clock::Clock;
use kangentic_shared_domain::js;

/// A pass that did nothing is logged only from this time on.
pub const STARTUP_TIMING_LOG_THRESHOLD_MS: i64 = 50;

/// A pass that is under way.
#[derive(Debug, Clone)]
pub struct StartupTimer {
    /// `None` in a packaged build, which logs nothing.
    started_ms: Option<i64>,
    label: &'static str,
    project_id: String,
    work_verb: &'static str,
}

impl StartupTimer {
    /// `startStartupTimer`
    #[must_use]
    pub fn start(
        clock: &dyn Clock,
        is_packaged: bool,
        label: &'static str,
        project_id: &str,
        work_verb: &'static str,
    ) -> Self {
        Self {
            started_ms: (!is_packaged).then(|| clock.now_ms()),
            label,
            project_id: js::first_units(project_id, 8).to_owned(),
            work_verb,
        }
    }

    fn line(&self, now_ms: i64, work_count: usize) -> Option<String> {
        let elapsed = now_ms - self.started_ms?;
        if work_count == 0 && elapsed < STARTUP_TIMING_LOG_THRESHOLD_MS {
            return None;
        }
        let (label, project_id, work_verb) = (self.label, &self.project_id, self.work_verb);
        Some(format!(
            "[startup] {label}:{project_id} {work_verb}={work_count} ({elapsed}ms)"
        ))
    }

    /// Logs the pass, which did `work_count` things.
    pub fn done(&self, clock: &dyn Clock, work_count: usize) {
        if let Some(line) = self.line(clock.now_ms(), work_count) {
            tracing::info!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct At(i64);

    impl Clock for At {
        fn now_ms(&self) -> i64 {
            self.0
        }
    }

    /// Read off the original's code. The recorder cannot stand in for Electron's `app.isPackaged`.
    #[test]
    fn logs_a_pass_that_worked_or_took_long() {
        let start = |is_packaged| {
            StartupTimer::start(
                &At(100),
                is_packaged,
                "autoSpawnTasks",
                "0123456789",
                "spawned",
            )
        };
        assert_eq!(start(false).line(149, 0), None);
        assert_eq!(
            start(false).line(150, 0).as_deref(),
            Some("[startup] autoSpawnTasks:01234567 spawned=0 (50ms)")
        );
        assert_eq!(
            start(false).line(100, 2).as_deref(),
            Some("[startup] autoSpawnTasks:01234567 spawned=2 (0ms)")
        );
        assert_eq!(start(true).line(9_000, 2), None);
    }
}
