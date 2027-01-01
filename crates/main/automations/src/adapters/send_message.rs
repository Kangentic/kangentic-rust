//! `adapters/send-message/`: types a message into the task's agent.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutoCommandMode, AutomationConfig, AutomationTrigger, AutomationType, OrUnknown,
};

use crate::adapters::adapter::{
    AutomationAdapter, AutomationOutcome, MessageDelivery, PendingPrompt, RunContext,
};
use crate::app::Failure;

#[derive(Debug, Clone, Copy, Default)]
pub struct SendMessageAdapter;

/// The message. A row of an older version has it under `command`.
fn read_message(config: &AutomationConfig) -> Option<String> {
    let message = config.message.as_deref().or(config.command.as_deref())?;
    Some(js::trim(message).to_owned()).filter(|message| !message.is_empty())
}

fn mode_of(config: &AutomationConfig) -> OrUnknown<AutoCommandMode> {
    let mode = config.mode.clone();
    mode.unwrap_or(OrUnknown::Known(AutoCommandMode::Immediate))
}

impl AutomationAdapter for SendMessageAdapter {
    fn id(&self) -> AutomationType {
        AutomationType::SendMessage
    }

    fn pending_prompt(&self, config: &AutomationConfig) -> Option<PendingPrompt> {
        Some(PendingPrompt {
            message: read_message(config)?,
            mode: mode_of(config),
        })
    }

    fn execute(
        &self,
        config: AutomationConfig,
        context: RunContext,
    ) -> LocalBoxFuture<'static, Result<AutomationOutcome, Failure>> {
        Box::pin(async move {
            let Some(message) = read_message(&config) else {
                return Ok(AutomationOutcome::new("No message to send."));
            };
            let delivery = MessageDelivery {
                message,
                mode: mode_of(&config),
                signal: context.signal,
                run_id: context.run_id,
            };
            let detail = (context.group.deliver_to_agent)(delivery).await?;
            let usual = if context.group.trigger == AutomationTrigger::Enter {
                "Sent"
            } else {
                "Delivered"
            };
            let detail = detail.filter(|detail| !detail.is_empty());
            Ok(AutomationOutcome::new(
                detail.unwrap_or_else(|| usual.to_owned()),
            ))
        })
    }
}
