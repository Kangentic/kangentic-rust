//! `priority-scale.ts`: the levels a task's priority counts through.

use std::borrow::Cow;

use kangentic_shared_types::{AppConfigBacklogPriority, DEFAULT_PRIORITY_CONFIG};

use kangentic_shared_domain::js;

/// `priorityScaleFrom(priorities)`: the project's own levels, or the ones the app starts with.
#[must_use]
pub fn priority_scale_from(
    priorities: Option<&[AppConfigBacklogPriority]>,
) -> Cow<'_, [AppConfigBacklogPriority]> {
    match priorities {
        Some(priorities) if !priorities.is_empty() => Cow::Borrowed(priorities),
        _ => DEFAULT_PRIORITY_CONFIG
            .iter()
            .map(|level| AppConfigBacklogPriority {
                label: level.label.to_owned(),
                color: level.color.to_owned(),
            })
            .collect(),
    }
}

/// `priorityIndexForName(name, scale)`: the level with this label, or the lowest. `None` is a name that is
/// not text.
#[must_use]
pub fn priority_index_for_name(name: Option<&str>, scale: &[AppConfigBacklogPriority]) -> usize {
    let wanted = js::trim(name.unwrap_or_default()).to_lowercase();
    if wanted.is_empty() || scale.is_empty() {
        return 0;
    }
    let found = scale
        .iter()
        .position(|level| js::trim(&level.label).to_lowercase() == wanted);
    // Jira's own names for the ends of its scale.
    found.unwrap_or(match wanted.as_str() {
        "highest" => scale.len() - 1,
        "lowest" => usize::from(scale.len() > 1),
        _ => 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::Value;

    #[test]
    fn falls_back_to_the_seeded_scale_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "priority-scale-from") {
            let priorities: Option<Vec<AppConfigBacklogPriority>> = case.argument(0);
            case.assert_returns(&priority_scale_from(priorities.as_deref()));
        }
    }

    #[test]
    fn finds_the_level_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "priority-index-for-name") {
            let name: Value = case.argument(0);
            let scale: Vec<AppConfigBacklogPriority> = case.argument(1);
            case.assert_returns(&priority_index_for_name(name.as_str(), &scale));
        }
    }
}
