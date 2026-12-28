//! `model-command.ts`: Codex's `/model [<model>] [--reasoning=<level>]`, which changes a running session.
//!
//! Codex refuses a model its picker does not show and a level the model does not list. So nothing is typed that
//! Codex's own list does not have.

use std::cmp::Ordering;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_domain::release::compare_versions;

use super::model_catalog::CodexModelCatalog;
use crate::launch::SettingsChangeSpec;
use crate::shared::{filled, js_regex};

/// The first release whose `/model` takes arguments.
pub const MODEL_COMMAND_SINCE: &str = "0.164.0";

/// `takesModelCommandArguments(version)`
#[must_use]
pub fn takes_model_command_arguments(version: Option<&str>) -> bool {
    filled(version.map(js::trim)).is_some_and(|known| {
        js_regex!(r"^\d+\.\d+").is_match(known)
            && compare_versions(known, MODEL_COMMAND_SINCE) != Ordering::Less
    })
}

/// One word that Codex does not read as a flag.
fn typed_argument() -> &'static JsRegex {
    js_regex!(r"^[A-Za-z0-9][A-Za-z0-9._:/-]*$")
}

/// `codexModelCommand(spec, catalog)`: the line to type, or `None` when Codex would not take one.
///
/// A new model keeps the session's effort where it lists that. Codex would set the model's default otherwise.
#[must_use]
pub fn codex_model_command(
    spec: &SettingsChangeSpec,
    catalog: &CodexModelCatalog,
) -> Option<String> {
    let model = filled(spec.model.as_deref().map(js::trim));
    let effort = filled(spec.effort.as_deref().map(js::trim)).filter(|effort| {
        typed_argument().is_match(effort) && catalog.accepts_effort(effort, model)
    });
    if spec.model_changed {
        let model = model.filter(|model| {
            typed_argument().is_match(model) && catalog.models.iter().any(|listed| listed == model)
        })?;
        Some(match effort {
            Some(effort) => format!("/model {model} --reasoning={effort}"),
            None => format!("/model {model}"),
        })
    } else if spec.effort_changed {
        effort.map(|effort| format!("/model --reasoning={effort}"))
    } else {
        None
    }
}
