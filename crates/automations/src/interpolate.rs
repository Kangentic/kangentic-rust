//! `interpolate-config.ts`: the task's values, put into what a row says.

use kangentic_agent_launch::prompt::{TemplateVars, interpolate_template};
use kangentic_shared_content::automations::manifest::{AutomationField, AutomationFieldEscape};
use kangentic_shared_domain::templates::{TemplateEscape, apply_template_escape};
use kangentic_shared_types::AutomationConfig;

const fn escape_of(field: &AutomationField) -> TemplateEscape {
    match field.escape {
        AutomationFieldEscape::None => TemplateEscape::None,
        AutomationFieldEscape::Shell => TemplateEscape::Shell,
        AutomationFieldEscape::Json => TemplateEscape::Json,
        AutomationFieldEscape::Url => TemplateEscape::Url,
    }
}

/// The text a field of the manifest writes to. A test holds this against every field that takes variables.
pub(crate) fn text_of<'config>(
    config: &'config mut AutomationConfig,
    key: &str,
) -> Option<&'config mut Option<String>> {
    Some(match key {
        "url" => &mut config.url,
        "body" => &mut config.body,
        "message" => &mut config.message,
        "command" => &mut config.command,
        "script" => &mut config.script,
        "title" => &mut config.title,
        "targetColumn" => &mut config.target_column,
        "agent" => &mut config.agent,
        "promptTemplate" => &mut config.prompt_template,
        _ => return None,
    })
}

/// The row's fields with the variables filled in, each value escaped for the place it goes to.
#[must_use]
pub fn interpolate_automation_config(
    config: &AutomationConfig,
    fields: &[AutomationField],
    variables: &TemplateVars,
) -> AutomationConfig {
    let mut next = config.clone();
    for field in fields.iter().filter(|field| field.template_variables) {
        let Some(Some(text)) = text_of(&mut next, field.key) else {
            continue;
        };
        let escape = escape_of(field);
        let escaped: TemplateVars = variables
            .iter()
            .map(|(name, value)| (name.clone(), apply_template_escape(value, escape)))
            .collect();
        *text = interpolate_template(text, &escaped);
    }
    next
}

/// A Text match with the variables filled in. A value is matched as it is, so what a pattern reads as a sign is
/// taken out of it.
#[must_use]
pub fn interpolate_text_match(patterns: &str, variables: &TemplateVars) -> String {
    if !patterns.contains("{{") {
        return patterns.to_owned();
    }
    let literal: TemplateVars = variables
        .iter()
        .filter(|(name, _)| *name != "agentReply")
        .map(|(name, value)| (name.clone(), value.replace(['*', '!', '\r', '\n'], " ")))
        .collect();
    interpolate_template(patterns, &literal)
}
