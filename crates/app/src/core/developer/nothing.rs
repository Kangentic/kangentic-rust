//! A build that has no tools for developers, which is every one that is shipped.

use std::future::ready;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_core::server::DevtoolsRegister;
use kangentic_agents_opencode_goose::task_detail::DetailOwnerRegistry;
use kangentic_app_core::program::{Later, Program};
use kangentic_app_core::quit::clean_up::StepError;
use kangentic_app_core::start::StartupTimer;
use kangentic_app_services::task_cleanup::outside::WorktreePreviews;
use tokio::sync::Notify;

use super::{DeveloperFrom, StartsPrograms, TracesOfSessions};
use crate::core::desk::Desk;
use crate::core::log::Records;
use crate::core::thread::Registry;

/// See the module above.
#[derive(Clone, Default)]
pub struct Developer(());

#[expect(clippy::unused_self, reason = "a build for developers has the same functions")]
impl Developer {
    pub fn begin(&self, _: &Desk, _: &Records, _: &Arc<Notify>) {}

    pub fn times_starts(programs: StartsPrograms) -> StartsPrograms {
        programs
    }

    pub fn traces(&self) -> TracesOfSessions {
        TracesOfSessions::none()
    }

    pub fn detail_owners(&self) -> DetailOwnerRegistry {
        DetailOwnerRegistry::new()
    }

    pub fn previews(&self) -> Option<Rc<dyn WorktreePreviews>> {
        None
    }

    pub fn tools_of_agents(&self) -> Option<DevtoolsRegister> {
        None
    }

    pub fn parts_are_made(&self, _: &DeveloperFrom<'_>) {}

    pub fn answer(&self, _: &mut Registry) {}

    pub fn times_the_start(&self, _: &Arc<StartupTimer>) {}

    pub fn install(&self, _: &Rc<Program>) -> Result<(), StepError> {
        Ok(())
    }

    pub fn refresh(&self) {}

    pub fn quit(&self) {}

    pub fn register_preview_tools(&self, _: &str) -> Result<(), StepError> {
        Ok(())
    }

    pub fn create_preview_clone(&self, _: &str) -> Later<String> {
        Box::pin(ready(Err("this build opens no preview".into())))
    }

    pub fn fill_preview_clone(&self, _: &str) -> Later<()> {
        Box::pin(ready(Ok(())))
    }

    pub fn preview_task_label(&self, _: &str) -> Option<String> {
        None
    }
}
