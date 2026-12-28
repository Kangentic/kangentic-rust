//! Passing the settings on to what runs already (`apply-runtime-config.ts`), after each change of them.

use std::path::Path;

use kangentic_shared_domain::agent::agent_session_cap;
use kangentic_shared_types::Number;
use serde_json::{Value, json};

use super::{ConfigManager, Values, app_config};

/// How much a model of an agent can hold, as an earlier session found out.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoveredContextWindow {
    pub model_id: String,
    pub context_window_size: Number,
}

/// The parts of the running app that keep a setting for themselves.
pub trait RuntimeSettings {
    /// How many agents run at once (`SessionManager.setMaxConcurrent`). None is no limit.
    fn set_max_concurrent(&self, limit: Option<Number>);
    /// The shell of new terminals (`SessionManager.setShell`). None is the system's.
    fn set_shell(&self, shell: Option<&str>);
    /// The minutes until an agent that waits on the user is paused (`SessionManager.setIdleTimeout`). 0 is off.
    fn set_idle_timeout(&self, minutes: Number);
    /// `SessionManager.hydrateDiscoveredContextWindows`.
    fn hydrate_discovered_context_windows(&self, windows: Vec<DiscoveredContextWindow>);
    /// `applyStayAwakeSetting`.
    fn apply_stay_awake(&self, on: bool);
    /// `applyAutoUpdateSetting`.
    fn apply_auto_update(&self, on: bool);
    /// Tells the developer tools to look again (`notifyDevtoolsRefresh`). A release does nothing here.
    fn notify_devtools_refresh(&self);
}

/// `project` is the open one.
pub fn apply_runtime_config(
    runtime: &dyn RuntimeSettings,
    configs: &ConfigManager,
    project: Option<&Path>,
) {
    apply(runtime, &configs.effective_config(project), &configs.load());
}

fn apply(runtime: &dyn RuntimeSettings, effective: &Values, global: &Values) {
    let typed = app_config(effective);
    runtime.set_max_concurrent(agent_session_cap(Some(&typed.agent)));
    runtime.set_shell(typed.terminal.shell.as_deref());
    // From the global file alone. A project's file can hold an old 0, which must not turn the timer off.
    let agent = app_config(global).agent;
    runtime.set_idle_timeout(if agent.idle_timeout_enabled {
        agent.idle_timeout_minutes
    } else {
        Number::ZERO
    });
    let is_on = |key: &str| global.get(key) != Some(&json!(false));
    runtime.apply_stay_awake(is_on("stayAwake"));
    runtime.apply_auto_update(is_on("autoUpdate"));
    let by_agent = effective
        .get("discoveredContextWindowsByAgent")
        .and_then(Value::as_object);
    let windows = by_agent
        .into_iter()
        .flat_map(Values::values)
        .filter_map(Value::as_object)
        .flatten()
        .filter_map(|(model_id, size)| {
            Some(DiscoveredContextWindow {
                model_id: model_id.clone(),
                context_window_size: Number::new(size.as_f64()?),
            })
        })
        .collect();
    runtime.hydrate_discovered_context_windows(windows);
    runtime.notify_devtools_refresh();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::values::platform_defaults;
    use kangentic_shared_domain::config::deep_merge_config;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Told(RefCell<Vec<Value>>);

    impl RuntimeSettings for Told {
        fn set_max_concurrent(&self, limit: Option<Number>) {
            self.0.borrow_mut().push(json!(["setMaxConcurrent", limit]));
        }
        fn set_shell(&self, shell: Option<&str>) {
            self.0.borrow_mut().push(json!(["setShell", shell]));
        }
        fn set_idle_timeout(&self, minutes: Number) {
            self.0.borrow_mut().push(json!(["setIdleTimeout", minutes]));
        }
        fn hydrate_discovered_context_windows(&self, windows: Vec<DiscoveredContextWindow>) {
            let windows: Vec<Value> = windows
                .iter()
                .map(|window| json!({ "modelId": window.model_id, "contextWindowSize": window.context_window_size }))
                .collect();
            self.0
                .borrow_mut()
                .push(json!(["hydrateDiscoveredContextWindows", windows]));
        }
        fn apply_stay_awake(&self, on: bool) {
            self.0.borrow_mut().push(json!(["stayAwake", on]));
        }
        fn apply_auto_update(&self, on: bool) {
            self.0.borrow_mut().push(json!(["autoUpdate", on]));
        }
        fn notify_devtools_refresh(&self) {}
    }

    fn told(effective: &Value, global: &Value) -> Vec<Value> {
        let merged = |changes: &Value| {
            deep_merge_config(platform_defaults("linux"), changes.as_object().unwrap())
        };
        let told = Told::default();
        apply(&told, &merged(effective), &merged(global));
        told.0.into_inner()
    }

    /// The cases of the original's `tests/unit/apply-runtime-config.test.ts`. No recording holds them, because
    /// the original imports the developer tools, and with them the whole app.
    #[test]
    fn passes_on_every_setting() {
        let effective = json!({
            "agent": { "maxConcurrentSessions": 5, "idleTimeoutMinutes": 0 },
            "terminal": { "shell": "/usr/bin/fish" },
            "autoUpdate": false,
            "stayAwake": false,
            "discoveredContextWindowsByAgent": {
                "claude": { "claude-opus-4-8": 1_000_000, "claude-sonnet-4-5": 200_000 },
                "codex": { "gpt-5.3-codex": 258_400 },
            },
        });
        assert_eq!(
            told(
                &effective,
                &json!({ "agent": { "idleTimeoutMinutes": 45 } })
            ),
            [
                json!(["setMaxConcurrent", 5]),
                json!(["setShell", "/usr/bin/fish"]),
                json!(["setIdleTimeout", 45]),
                json!(["stayAwake", true]),
                json!(["autoUpdate", true]),
                json!(["hydrateDiscoveredContextWindows", [
                    { "modelId": "claude-opus-4-8", "contextWindowSize": 1_000_000 },
                    { "modelId": "claude-sonnet-4-5", "contextWindowSize": 200_000 },
                    { "modelId": "gpt-5.3-codex", "contextWindowSize": 258_400 },
                ]]),
            ]
        );
    }

    #[test]
    fn a_switch_that_is_off_wins_over_its_number() {
        let effective = json!({ "agent": { "maxConcurrentSessionsEnabled": false, "maxConcurrentSessions": 5 } });
        let global = json!({ "agent": { "idleTimeoutEnabled": false }, "autoUpdate": false, "stayAwake": false });
        assert_eq!(
            told(&effective, &global),
            [
                json!(["setMaxConcurrent", null]),
                json!(["setShell", null]),
                json!(["setIdleTimeout", 0]),
                json!(["stayAwake", false]),
                json!(["autoUpdate", false]),
                json!(["hydrateDiscoveredContextWindows", []]),
            ]
        );
    }
}
