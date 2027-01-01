//! `adapters/move-to-column/`: moves the task on, with a message for the agent there.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::automations::manifest::automation_move_target_name;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutomationConfig, AutomationType};

use crate::adapters::adapter::{AutomationAdapter, AutomationOutcome, MoveRequest, RunContext};
use crate::app::Failure;
use crate::held_messages::move_message_outcome::move_message_pending_detail;
use crate::runner::errors::AutomationError;

#[derive(Debug, Clone, Copy, Default)]
pub struct MoveToColumnAdapter;

impl AutomationAdapter for MoveToColumnAdapter {
    fn id(&self) -> AutomationType {
        AutomationType::MoveToColumn
    }

    fn execute(
        &self,
        config: AutomationConfig,
        context: RunContext,
    ) -> LocalBoxFuture<'static, Result<AutomationOutcome, Failure>> {
        Box::pin(async move {
            let Some(move_task) = &context.group.move_task else {
                let reason = "Move to column can move a task only at a turn end or from Run again.";
                return Err(AutomationError::Other(reason.to_owned()).into());
            };
            let column = automation_move_target_name(AutomationType::MoveToColumn, &config)
                .map(str::to_owned);
            let message = config
                .message
                .filter(|message| !js::trim(message).is_empty());
            let has_message = message.is_some();
            let request = MoveRequest {
                column,
                message,
                reason: context.automation_name,
                run_id: context.run_id,
            };
            let column_name = move_task(request).await?;
            Ok(AutomationOutcome::new(if has_message {
                move_message_pending_detail(&column_name)
            } else {
                format!("Moved to {column_name}.")
            }))
        })
    }
}
