//! A changed setting, shown before it is saved. The original shows it once the file is written and read again, which
//! takes the switch somebody pressed several frames.

use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::{AppConfig, ConfigPatch};
use serde_json::{Map, Value};

fn members(config: &AppConfig) -> Option<Map<String, Value>> {
    match serde_json::to_value(config) {
        Ok(Value::Object(members)) => Some(members),
        _ => None,
    }
}

fn over(config: Map<String, Value>, patch: &Map<String, Value>) -> Option<AppConfig> {
    serde_json::from_value(deep_merge_config(config, patch).into()).ok()
}

/// The part of a change that no setting of the open project hides.
fn seen_part(
    patch: &Map<String, Value>,
    own: &Map<String, Value>,
    in_project: &Map<String, Value>,
) -> Map<String, Value> {
    let mut seen = Map::new();
    for (key, value) in patch {
        let (own, in_project) = (own.get(key), in_project.get(key));
        if let (Value::Object(value), Some(Value::Object(own)), Some(Value::Object(in_project))) =
            (value, own, in_project)
        {
            seen.insert(key.clone(), seen_part(value, own, in_project).into());
        } else if own == in_project {
            seen.insert(key.clone(), value.clone());
        }
    }
    seen
}

/// The settings of the person and those of the open project once `patch` is saved. `None` for a value that does not
/// fit, and then the answer shows what becomes of it.
pub(crate) fn once_saved(
    own: &AppConfig,
    in_project: &AppConfig,
    patch: &ConfigPatch,
) -> Option<(AppConfig, AppConfig)> {
    if own == in_project {
        let saved = over(members(own)?, &patch.0)?;
        return Some((saved.clone(), saved));
    }
    let (own, in_project) = (members(own)?, members(in_project)?);
    let seen = seen_part(&patch.0, &own, &in_project);
    Some((over(own, &patch.0)?, over(in_project, &seen)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn patch(value: Value) -> ConfigPatch {
        serde_json::from_value(value).unwrap()
    }

    fn with(value: Value) -> AppConfig {
        over(members(&AppConfig::default()).unwrap(), &patch(value).0).unwrap()
    }

    #[test]
    fn a_change_shows_in_both() {
        let config = AppConfig::default();
        let is_on = config.animations_enabled;
        let change =
            patch(json!({ "animationsEnabled": !is_on, "agent": { "maxConcurrentSessions": 3 } }));
        let (own, in_project) = once_saved(&config, &config, &change).unwrap();
        for saved in [own, in_project] {
            assert_eq!(saved.animations_enabled, !is_on);
            assert_eq!(
                members(&saved).unwrap()["agent"]["maxConcurrentSessions"],
                3
            );
        }
    }

    #[test]
    fn a_setting_of_the_project_goes_on_hiding_the_persons() {
        let own = AppConfig::default();
        let in_project = with(json!({ "agent": { "maxConcurrentSessions": 7 } }));
        let change =
            patch(json!({ "agent": { "maxConcurrentSessions": 3, "idleTimeoutMinutes": 9 } }));
        let (own, in_project) = once_saved(&own, &in_project, &change).unwrap();
        let agent = |config: &AppConfig| members(config).unwrap()["agent"].clone();
        assert_eq!(agent(&own)["maxConcurrentSessions"], 3);
        assert_eq!(agent(&in_project)["maxConcurrentSessions"], 7);
        assert_eq!(agent(&in_project)["idleTimeoutMinutes"], 9);
    }

    #[test]
    fn a_value_that_does_not_fit_waits_for_the_answer() {
        let config = AppConfig::default();
        assert!(
            once_saved(
                &config,
                &config,
                &patch(json!({ "animationsEnabled": "yes" }))
            )
            .is_none()
        );
    }
}
