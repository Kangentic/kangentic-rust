//! The model and effort a task's pills show, and whether the agent itself said so.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PillProvenance<'a> {
    pub value: Option<&'a str>,
    /// Whether the running agent reported it. The others are what it will be started with.
    pub is_live: bool,
}

/// Where a pill's value can come from, the nearest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PillSources<'a> {
    pub live: Option<&'a str>,
    pub task_override: Option<&'a str>,
    pub swimlane_override: Option<&'a str>,
    pub project_default: Option<&'a str>,
}

#[must_use]
pub fn resolve_effort_display<'a>(sources: &PillSources<'a>) -> PillProvenance<'a> {
    let configured = sources.task_override.or(sources.swimlane_override);
    PillProvenance {
        value: sources.live.or(configured).or(sources.project_default),
        is_live: sources.live.is_some(),
    }
}

/// `telemetry_landed` is whether the live name came with the agent's own numbers. An empty override counts as none
/// here, which it does not for an effort.
#[must_use]
pub fn resolve_model_display<'a>(
    sources: &PillSources<'a>,
    telemetry_landed: bool,
) -> PillProvenance<'a> {
    let is_set = |name: &&str| !name.is_empty();
    let configured = sources.task_override.filter(is_set);
    let configured = configured.or_else(|| sources.swimlane_override.filter(is_set));
    PillProvenance {
        value: sources.live.or(configured).or(sources.project_default),
        is_live: sources.live.is_some() && telemetry_landed,
    }
}
