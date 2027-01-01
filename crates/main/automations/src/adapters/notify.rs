//! `adapters/notify/`: tells the user, on the desktop and the phones.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutomationConfig, AutomationType, NotificationInput};

use crate::adapters::adapter::{AutomationAdapter, AutomationOutcome, RunContext};
use crate::app::Failure;

#[derive(Debug, Clone, Copy, Default)]
pub struct NotifyAdapter;

/// The text without the space around it, or `usual` when there is none.
fn text_or(text: Option<&str>, usual: &str) -> String {
    let text = js::trim(text.unwrap_or_default());
    if text.is_empty() { usual } else { text }.to_owned()
}

impl AutomationAdapter for NotifyAdapter {
    fn id(&self) -> AutomationType {
        AutomationType::Notify
    }

    fn execute(
        &self,
        config: AutomationConfig,
        context: RunContext,
    ) -> LocalBoxFuture<'static, Result<AutomationOutcome, Failure>> {
        Box::pin(async move {
            let group = context.group;
            (group.show_notification)(NotificationInput {
                title: text_or(config.title.as_deref(), &group.task.title),
                body: text_or(config.body.as_deref(), &group.column.name),
                project_id: group.project_id.clone(),
                task_id: group.task.id.clone(),
                event: None,
            })?;
            Ok(AutomationOutcome::new("Shown"))
        })
    }
}
