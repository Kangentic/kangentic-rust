//! What a session's output says of a pull request.

use std::rc::Rc;

use kangentic_pr::linking::LinkPrOptions;
use kangentic_pr::shared::connector::PrLookupCaller;

use super::AppSessions;

impl AppSessions {
    /// `pr-candidate`
    pub(super) fn pull_request_named(self: &Rc<Self>, session_id: &str, scrollback: &str) {
        let linking = self.parts.pull_requests.link(LinkPrOptions {
            session_id: Some(session_id.to_owned()),
            scrollback: Some(scrollback.to_owned()),
            bypass_throttle: true,
            ..LinkPrOptions::new(PrLookupCaller::LinkPass)
        });
        let (app, session_id) = (self.clone(), session_id.to_owned());
        self.spawn(async move {
            if let Err(error) = linking.await {
                app.parts
                    .reports
                    .report("pr", &*error, &[("stage", "link")], &[]);
                tracing::error!(
                    "[pr-candidate] Failed to resolve PR for session {session_id}: {error}"
                );
            }
        });
    }

    /// `branch-pushed`
    pub(super) fn branch_pushed(self: &Rc<Self>, session_id: &str, branch: &str) {
        let session = self.parts.sessions.get(session_id);
        if session.is_none_or(|session| session.transient == Some(true)) {
            return;
        }
        let recording = self
            .parts
            .pull_requests
            .record_pushed_branch(session_id, branch);
        let (app, session_id) = (self.clone(), session_id.to_owned());
        self.spawn(async move {
            if let Err(error) = recording.await {
                app.report("pushed_branch_record", &*error);
                tracing::error!(
                    "[branch-pushed] Failed to record pushed branch for session {session_id}: {error}"
                );
            }
        });
    }
}
