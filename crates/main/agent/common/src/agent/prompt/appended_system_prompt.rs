//! `appended-system-prompt.ts`

use kangentic_shared_domain::js;

use crate::agent::hooks::browser_policy_hook::BROWSER_POLICY_PROMPT;
use crate::agent::lines_of;

/// `appendedSystemPrompt(options)`: what a start adds to the agent's system prompt, on one line. The two are
/// `CommandOptions.systemPrompt` and `CommandOptions.browserAutomationEnabled`.
#[must_use]
pub fn appended_system_prompt(
    system_prompt: Option<&str>,
    browser_automation_enabled: bool,
) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(prompt) = system_prompt.filter(|prompt| !prompt.is_empty()) {
        let lines: Vec<&str> = lines_of(prompt)
            .map(js::trim)
            .filter(|line| !line.is_empty())
            .collect();
        parts.push(lines.join(" "));
    }
    if browser_automation_enabled {
        parts.push(BROWSER_POLICY_PROMPT.to_owned());
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn joins_the_prompts_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "appended-system-prompt") {
            let system_prompt: Option<String> = case.argument(0);
            let enabled = case.argument::<Option<bool>>(1) == Some(true);
            case.assert_returns(&appended_system_prompt(system_prompt.as_deref(), enabled));
        }
    }
}
