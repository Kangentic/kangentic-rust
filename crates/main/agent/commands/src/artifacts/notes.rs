//! `handleArtifactNotes`: passes the owner's words about a design on to the task's Design agent.

use kangentic_artifacts::artifacts::design_roles::{
    DesignRole, DesignSendRefusal, notes_relay_reply,
};
use kangentic_artifacts::delivery::notes_relay::{RelayOutcome, RelayedNotes};
use kangentic_shared_content::artifacts::local_artifacts::latest_version;
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_types::Number;
use serde_json::{Value, json};

use super::{
    Routing, has_version, named_artifact, no_version, routed, short_session, store_of, task_of,
};
use crate::context::CommandContext;
use crate::error::{Result, decline};
use crate::params::Params;
use crate::response::CommandResponse;

const MAX_RELAYED_NOTES_CHARS: usize = 4_000;

fn refuse<T>(refusal: &DesignSendRefusal) -> Result<T> {
    decline(refusal.to_string())
}

pub(crate) async fn relay_notes(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let is_outside = match context.caller.design_role {
        Some(DesignRole::Drawer) => return refuse(&DesignSendRefusal::FromDesignAgent),
        None | Some(DesignRole::Unset) => return refuse(&DesignSendRefusal::NoneSet),
        Some(DesignRole::TaskAgent) => false,
        Some(DesignRole::Outside) => true,
    };
    let notes = params.text("notes").map(trim).unwrap_or_default();
    if notes.is_empty() {
        return decline("Pass notes: the owner's words about the version, as they wrote them.");
    }
    if length(notes) > MAX_RELAYED_NOTES_CHARS {
        return decline(format!(
            "The notes are {} characters; a relay holds at most {MAX_RELAYED_NOTES_CHARS}. Send the rest in a second call.",
            length(notes)
        ));
    }
    let for_evaluation = params.given("forEvaluation") == Some(&Value::Bool(true));
    let is_named = params.text("taskId").is_some_and(|id| !trim(id).is_empty());
    if is_outside && !is_named {
        return refuse(&DesignSendRefusal::NoTask);
    }
    let task = task_of(params, context)?;
    let number = task.display_id;
    if is_outside || context.caller.task_id.as_deref() != Some(&task.id) {
        if !for_evaluation {
            return refuse(&DesignSendRefusal::NotYourTask(number.to_string()));
        }
        tracing::info!(
            "[DESIGN-AGENT] outside notes relay for evaluation (task #{number}, session {})",
            short_session(context)
        );
    }
    let artifact = named_artifact(params, &store_of(context)?, &task).await?;
    let asked = match params.value("version") {
        None => latest_version(&artifact),
        Some(Value::Number(number)) => Some(Number::new(number.as_f64().unwrap_or(f64::NAN))),
        Some(_) => {
            return decline("Pass version as a version number. Omit it for the latest version.");
        }
    };
    let Some(version) = asked else {
        return decline(format!(
            "\"{}\" has no saved version yet, so there is nothing to relay notes on.",
            artifact.name
        ));
    };
    if !has_version(&artifact, version) {
        return decline(no_version(&artifact, version));
    }
    let relayed = RelayedNotes {
        artifact_id: artifact.id.clone(),
        version,
        notes: notes.to_owned(),
    };
    let relay = &context.app.artifacts.notes_relay;
    let outcome = relay.relay(&context.project_id, &task, relayed).await?;
    let is_starting = matches!(outcome, RelayOutcome::Starting);
    let response = CommandResponse::told(
        notes_relay_reply(number, version, &artifact.name, is_starting),
        json!({
            "artifactId": artifact.id,
            "version": version,
            "arrival": if is_starting { "starting" } else { "sent" },
        }),
    );
    Ok(routed(context, Routing::Said, response))
}
