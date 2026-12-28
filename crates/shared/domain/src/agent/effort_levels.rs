//! The effort levels a picker offers.

use kangentic_shared_types::AgentCapabilities;

/// The levels a model takes: its own when the agent lists them by model, otherwise the agent's.
#[must_use]
pub fn effort_levels_for_model<'a>(
    capabilities: Option<&'a AgentCapabilities>,
    model: Option<&str>,
) -> &'a [String] {
    let Some(capabilities) = capabilities else {
        return &[];
    };
    let own = model
        .filter(|model| !model.is_empty())
        .and_then(|model| capabilities.effort_levels_by_model.as_ref()?.get(model));
    own.or(capabilities.effort_levels.as_ref())
        .map_or(&[], Vec::as_slice)
}

/// The levels an interactive session can take. Where they follow the model, none until a model is chosen.
#[must_use]
pub fn session_effort_levels<'a>(
    capabilities: Option<&'a AgentCapabilities>,
    model: Option<&str>,
) -> &'a [String] {
    let follows_model = capabilities
        .is_some_and(|capabilities| capabilities.session_effort_follows_model == Some(true));
    if !follows_model {
        return effort_levels_for_model(capabilities, None);
    }
    match model {
        Some(model) if !model.is_empty() => effort_levels_for_model(capabilities, Some(model)),
        _ => &[],
    }
}
