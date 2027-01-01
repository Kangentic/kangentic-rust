//! The browser of the agent that asks for a capture.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_browser_sessions::drive::pane_driver::{
    BodyError, DriveRefusal, DriveRequest, DriveTier, PaneDriver,
};
use kangentic_browser_sessions::drive::targets::TargetSelector;
use kangentic_browser_sessions::pane::pane_opener::{OpenPaneInput, PaneCaller, PaneOpener};
use kangentic_browser_sessions::registry::guests::GuestPage;
use kangentic_shared_types::BrowserPaneOpenPurpose;

use super::DriverFiles;
use crate::originals::pane::{CallerBrowser, PaneAnswer};

/// An agent's own browser. A capture with it goes in a task of its own, which is waited for. The original's call
/// goes on when its caller hangs up, and a future that is dropped stops halfway, with a page open that nobody asked
/// for any more.
pub struct AgentBrowser {
    pub driver: Arc<PaneDriver>,
    pub opener: Arc<PaneOpener>,
    /// Who asks. The task id is the browser's owner: a task, a Command Terminal or a Design agent. The capability
    /// is not used. A page is read at the tier that leaves it to the user, and opened at the one that navigates.
    pub caller: PaneCaller,
}

#[async_trait]
impl CallerBrowser for AgentBrowser {
    fn owner(&self) -> Option<&str> {
        self.caller.task_id.as_deref()
    }

    async fn read(&self, script: String) -> Result<PaneAnswer, DriveRefusal> {
        let request = DriveRequest {
            selector: TargetSelector {
                session_id: None,
                task_id: None,
                project_id: Some(self.caller.project_id.clone()),
                caller_session_id: self.caller.session_id.clone(),
                caller_task_id: self.caller.task_id.clone(),
            },
            capability: DriveTier::Observe,
            config: self.caller.config,
            lock_wait: None,
        };
        let read = self.driver.with_guest(request, |guest, _| async move {
            let evaluated = guest.driver.bounded_evaluate(&script).await;
            let url = guest
                .page
                .url()
                .map_err(|error| BodyError::Other(error.message))?;
            Ok(PaneAnswer {
                evaluated: evaluated.map_err(|error| error.0),
                url,
                files: Arc::new(DriverFiles::new(Arc::<dyn GuestPage>::clone(&guest.page))),
                note: None,
            })
        });
        let read = read.await?;
        Ok(PaneAnswer {
            note: read.note,
            ..read.data
        })
    }

    async fn open(&self) -> Result<Option<&'static str>, DriveRefusal> {
        let input = OpenPaneInput {
            caller: PaneCaller {
                capability: DriveTier::Navigate,
                ..self.caller.clone()
            },
            url: None,
            purpose: BrowserPaneOpenPurpose::OwnWork,
            reason: "reading the page to draw from".to_owned(),
            for_capture: true,
        };
        Ok(self.opener.open(input).await?.note)
    }
}
