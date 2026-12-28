//! The names of a project's priority levels, which the file has in the place of their numbers
//! (`priority-levels.ts`).

use std::error::Error;
use std::sync::Arc;

use kangentic_shared_content::automations::filter::PriorityLevelName;
use kangentic_shared_types::DEFAULT_PRIORITY_CONFIG;
use serde::Serialize;

/// The name of one level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PriorityLevel(pub String);

impl PriorityLevelName for PriorityLevel {
    fn label(&self) -> &str {
        &self.0
    }
}

/// The names of a project's own levels, the lowest first. None when it has none of its own.
pub type PriorityLevelLookup =
    Arc<dyn Fn(&str) -> Result<Option<Vec<String>>, Box<dyn Error + Send + Sync>> + Send + Sync>;

/// The names of a project's levels. Without a lookup, or when it fails or answers none, they are the app's own.
#[must_use]
pub fn board_priority_levels(
    lookup: Option<&PriorityLevelLookup>,
    project_id: &str,
) -> Vec<PriorityLevel> {
    let levels = lookup
        .filter(|_| !project_id.is_empty())
        .and_then(|lookup| lookup(project_id).ok().flatten())
        .filter(|levels| !levels.is_empty());
    let levels = levels.unwrap_or_else(|| {
        let labels = DEFAULT_PRIORITY_CONFIG.iter().map(|level| level.label);
        labels.map(str::to_owned).collect()
    });
    levels.into_iter().map(PriorityLevel).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn falls_back_to_the_apps_own_levels() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-priority-levels") {
            let kind: String = case.argument(0);
            let levels: Option<Vec<String>> = case.argument(1);
            let lookup: Option<PriorityLevelLookup> = match kind.as_str() {
                "none" => None,
                "fails" => Some(Arc::new(|_| Err("no database".into()))),
                _ => Some(Arc::new(move |_| Ok(levels.clone()))),
            };
            let project: Option<String> = case.argument(2);
            let project = project.unwrap_or_default();
            case.assert_returns(&board_priority_levels(lookup.as_ref(), &project));
        }
    }
}
