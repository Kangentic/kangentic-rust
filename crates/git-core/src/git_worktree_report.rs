//! `git-worktree-report.ts`: who hears of a failure of git's that nobody is shown.
//! [`crate::Git::worktree_reporter`] is `gitWorktreeReporter`.

use std::error::Error;
use std::sync::Arc;

/// `HandledReportLevel`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportLevel {
    /// The user saw it fail.
    Error,
    /// The user did not.
    Warning,
}

/// `ChokepointReporter` of `src/main/analytics/handled-report.ts`. It tells once per kind of failure, and
/// skips what is no defect.
pub trait ChokepointReporter: Send + Sync {
    /// `report(error, { tags, level })`. A tag is a fixed word, never a path or a title. Whether it was sent.
    fn report(
        &self,
        error: &(dyn Error + 'static),
        tags: &[(&'static str, &'static str)],
        level: ReportLevel,
    ) -> bool;
}

/// `createChokepointReporter(source)`
pub type CreateReporter = Arc<dyn Fn(&'static str) -> Arc<dyn ChokepointReporter> + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::PlainError;
    use crate::test_support::fake_git;

    #[test]
    fn reports_as_the_worktree_source() {
        let fake = fake_git();
        let error = PlainError::new("no");
        let sent = fake
            .git
            .worktree_reporter()
            .report(&error, &[("stage", "head_read")], ReportLevel::Error);
        assert!(sent);
        assert_eq!(fake.reports.all(), ["git_worktree: no [stage=head_read] Error"]);
    }
}
