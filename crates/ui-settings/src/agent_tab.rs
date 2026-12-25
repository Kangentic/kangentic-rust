//! Which agent a project starts, and how its command-line tool is found and run: `AgentTab.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::agents::List;
use kangentic_i18n::t;
use kangentic_shared_types::{
    AgentDetectionInfo, AgentDetectionInfoHostStatus, AppConfig, ConfigPatch, DEFAULT_AGENT, Project,
    StoredCliTarget, agent_default_permission, default_permissions,
};
use kangentic_ui_backlog::asking::{Show as _, ask, go_on, use_life};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{self, Timeout};
use kangentic_ui_dialogs::combobox::{Combobox, ComboboxOption};
use kangentic_ui_dialogs::model_combobox::{ModelCombobox, PlaceholderVariant};
use kangentic_ui_helpers_board::agent_display_name::{agent_display_name, agent_login_command};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::use_agent_capability_resolution::use_agent_capability_resolution;
use kangentic_ui_hooks::use_known_models::{
    use_model_aliases, use_model_context_windows, use_model_display_names,
};
use kangentic_ui_kit::icon::{BOT, CHECK, CIRCLE_EXCLAMATION_POINT, COPY, REFRESH_CW, SQUARE_TERMINAL};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_stats_accounts::app::{StatsAccountsApp, use_stats_accounts_app};
use kangentic_ui_stats_accounts::setting_props;
use kangentic_ui_stats_accounts::settings::setting_scope::{ScopedUpdate, SettingScope, use_scoped_update};
use kangentic_ui_stats_accounts::settings::settings_card::{CardRow, SettingsCard};
use kangentic_ui_stats_accounts::settings::shared::{INPUT_CLASS, ReportedError};
use kangentic_ui_stats_accounts::settings::use_settings_project::use_settings_project;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::config::OverrideEdit;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use wasm_bindgen_futures::JsFuture;

use crate::agent_execution_fields::AgentExecutionFields;
use crate::agent_launch_option_fields::AgentLaunchOptionFields;
use crate::rich::with_parts;
use crate::tile::{change, change_at, filled, glyph, ids, tile, typed};
use crate::toast::watch_save;
use crate::wait::after;

const COPIED_MS: i32 = 2000;
/// How long the button turns at least, so a quick answer is seen.
const REFRESH_MS: i32 = 800;

/// "Claude Code, Codex CLI and Gemini CLI".
fn join_names(names: &[String], conjunction: &str) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} {conjunction} {last}", first.join(", ")),
    }
}

/// The agents as the host or the folder of another project has them.
#[derive(Clone, PartialEq)]
struct ListedFor {
    project_path: String,
    agents: Shared<Vec<AgentDetectionInfo>>,
}

/// Asks for the agents of the project whose settings show while another one is open.
fn use_shown_agents(
    global_config: &Shared<AppConfig>,
    agent_list: Shared<Vec<AgentDetectionInfo>>,
    project: Option<&Project>,
    refresh_count: u32,
) -> Shared<Vec<AgentDetectionInfo>> {
    let core = use_core();
    let app = use_stats_accounts_app();
    let current_path = use_store(app.projects.store(), |state| {
        state.current_project.as_ref().map(|project| project.path.clone())
    });
    let mut listed = use_signal(|| None::<ListedFor>);
    let other_path = project
        .map(|project| project.path.clone())
        .filter(|path| Some(path) != current_path.as_ref());
    // The original asks again when it has a new object with the paths, whatever that holds: after the settings were
    // read again, and where the project has paths of its own after any change of the project's settings.
    let own_paths = use_store(app.configs.store(), |state| {
        let overrides = state.project_overrides.clone();
        overrides.filter(|overrides| {
            let agent = overrides.0.get("agent");
            agent.is_some_and(|agent| agent.get("cliPaths").is_some())
        })
    });
    let asks_again_on = (
        other_path.clone(),
        global_config.clone(),
        own_paths,
        refresh_count,
    );
    use_effect_on(asks_again_on, move |(other_path, ..)| {
        let project_path = other_path.clone()?;
        let (core, life) = (core.clone(), Life::default());
        let asked = life.clone();
        spawn(async move {
            let question = List {
                force_refresh: Some(false),
                project_path: Some(project_path.clone()),
            };
            // A failure leaves the list of the open project.
            if let Ok(agents) = ask(&core, question).await
                && !asked.is_over()
            {
                listed.set(Some(ListedFor {
                    project_path,
                    agents: Shared::new(agents),
                }));
            }
        });
        Some(life.end_on_drop())
    });
    match listed() {
        Some(listed) if Some(&listed.project_path) == other_path.as_ref() => listed.agents,
        _ => agent_list,
    }
}

/// Whether the command-line tool was found, at the end of the line of its path.
#[component]
fn CliStatus(agent: AgentDetectionInfo, wsl_agents: Vec<String>) -> Element {
    let test_id = format!("agent-cli-status-{}", agent.name);
    if agent.unsupported_target == Some(true) {
        let and = t!("and", context: "between agent names");
        let label = if wsl_agents.is_empty() {
            String::new()
        } else {
            t!(
                "Kangentic runs {wslAgentList} from WSL.",
                wslAgentList = join_names(&wsl_agents, &and)
            )
        };
        return rsx! {
            Tooltip {
                label,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "text-xs flex items-center gap-1 text-attention",
                        "data-testid": test_id.clone(),
                        ..tip,
                        Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 13.0 }
                        {t!("No WSL support")}
                    }
                },
            }
        };
    }
    if is_signed_out(&agent) {
        return rsx! {
            span { class: "text-xs flex items-center gap-1 text-amber-400",
                Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 13.0 }
                {t!("Not signed in")}
            }
        };
    }
    let distro = match agent.cli_target {
        Some(StoredCliTarget::StoredWslCliTarget(target)) => Some(target.distro),
        _ => None,
    };
    let version = agent.version.and_then(filled);
    rsx! {
        span { class: "flex items-center gap-1.5", "data-testid": test_id,
            if let Some(distro) = distro {
                span { class: "flex-shrink-0 rounded border border-edge px-1.5 text-[11px] leading-[18px] text-fg-muted",
                    {t!("WSL: {0}", 0 = distro)}
                }
            }
            span { class: if agent.found { "text-xs flex items-center gap-1 text-fg-faint" } else { "text-xs flex items-center gap-1 text-red-400/70" },
                if agent.found {
                    Icon { icon: CHECK, size: 13.0, class: "text-green-400" }
                    if let Some(version) = version {
                        {format!("v{}", version.strip_prefix('v').unwrap_or(&version))}
                    } else {
                        {t!("Detected")}
                    }
                } else {
                    Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 13.0 }
                    if agent.unsupported_on_host == Some(true) {
                        {t!("Not on hosts yet")}
                    } else if agent.host_status == Some(AgentDetectionInfoHostStatus::Unknown) {
                        {t!("Not checked")}
                    } else {
                        {t!("Not found")}
                    }
                }
            }
        }
    }
}

/// Installed, and known to have no login.
fn is_signed_out(agent: &AgentDetectionInfo) -> bool {
    agent.found && agent.authenticated == Some(Some(false))
}

/// The command that signs in, to copy.
#[component]
fn LoginLine(agent_name: String, command: &'static str, copied: bool, oncopied: EventHandler<()>) -> Element {
    let copy = move |_| {
        if let Some(window) = page::window() {
            let written = window.navigator().clipboard().write_text(command);
            // The original shows it as copied whether or not it was.
            spawn(async move { drop(JsFuture::from(written).await) });
        }
        oncopied.call(());
    };
    let line = t!(
        "Run <0>{loginCommand}</0> in your terminal to authenticate.",
        loginCommand = command
    );
    rsx! {
        div { class: "mt-1 text-xs text-amber-400/80 flex items-center gap-2",
            span {
                {with_parts(&line, |command| rsx! {
                    code { class: "font-mono", {command} }
                })}
            }
            button {
                r#type: "button",
                onclick: copy,
                class: "inline-flex items-center gap-1 text-accent hover:underline cursor-pointer",
                "aria-label": t!("Copy \"{loginCommand}\" to clipboard", loginCommand = command),
                "data-testid": "agent-tab-copy-login-{agent_name}",
                Icon { icon: COPY, size: 11.0 }
                if copied {
                    {t!("Copied!")}
                } else {
                    {t!("Copy", context: "verb")}
                }
            }
        }
    }
}

/// Where the tool of the project's agent is, and whether it was found there.
#[component]
fn CliPathRow(
    agent: AgentDetectionInfo,
    config: Shared<AppConfig>,
    wsl_agents: Vec<String>,
    refreshing: bool,
    onrefresh: EventHandler<()>,
    copied: bool,
    oncopied: EventHandler<()>,
) -> Element {
    let update_project = use_scoped_update(SettingScope::Project);
    let setting = setting_props!("agent.cliPaths");
    let name = agent.name.clone();
    let on_host = agent.host_id.is_some();
    let own_path = config.agent.cli_paths.get(&name).cloned().flatten();
    // An empty id of a host shows the path and still takes no typing, as in the original.
    let has_host_id = agent.host_id.as_deref().is_some_and(|id| !id.is_empty());
    let value = own_path.filter(|_| !has_host_id).unwrap_or_default();
    let placeholder = if has_host_id || agent.found {
        agent.path.clone()
    } else {
        Some(t!("Enter path manually"))
    };
    let refresh_tip = if agent.found {
        t!("Re-detect agent")
    } else {
        t!(
            "{displayName} not found - click to re-detect",
            displayName = &agent.display_name
        )
    };
    let detail = agent
        .detection_error
        .clone()
        .filter(|error| !error.is_empty() && !agent.found && agent.unsupported_target != Some(true));
    let login = agent_login_command(Some(&name)).filter(|_| is_signed_out(&agent));
    let save = {
        let (name, value) = (name.clone(), value.clone());
        move |event: FormEvent| {
            let path = filled(typed(&event, &value));
            update_project.save(change_at(&["agent", "cliPaths", &name], path));
        }
    };
    rsx! {
        CardRow {
            search_id: setting.search_id,
            label: t!("{displayName} path", displayName = &agent.display_name),
            description: setting.description,
            trailing: rsx! {
                CliStatus { agent: agent.clone(), wsl_agents }
            },
            div { class: "relative",
                // Saved with each letter, because the button beside it looks at the saved path.
                input {
                    r#type: "text",
                    value,
                    oninput: save,
                    disabled: on_host,
                    placeholder,
                    class: "{INPUT_CLASS} pr-8 placeholder-fg-muted",
                    "data-testid": "agent-cli-path-{name}",
                }
                Tooltip {
                    label: refresh_tip,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onrefresh.call(()),
                            disabled: refreshing,
                            class: "absolute right-2.5 top-1/2 -translate-y-1/2 transition-colors disabled:opacity-50",
                            "aria-label": t!("Re-detect agent"),
                            ..tip,
                            Icon {
                                icon: REFRESH_CW,
                                size: 16.0,
                                class: if refreshing { "text-fg-faint hover:text-fg-muted animate-spin" } else { "text-fg-faint hover:text-fg-muted " },
                            }
                        }
                    },
                }
            }
            if let Some(error) = detail {
                ReportedError { error, test_id: "agent-cli-detail-{name}" }
            }
            if let Some(command) = login {
                LoginLine { agent_name: name.clone(), command, copied, oncopied }
            }
        }
    }
}

/// What new sessions of the project start with.
#[component]
fn ProjectDefaultsCard(config: Shared<AppConfig>, agents: Shared<Vec<AgentDetectionInfo>>) -> Element {
    let app = use_stats_accounts_app();
    let configs = app.configs.store();
    let update_project = use_scoped_update(SettingScope::Project);
    let life = use_life();
    let project = use_settings_project();
    let agent = project.as_ref().map_or_else(
        || DEFAULT_AGENT.to_owned(),
        |project| project.default_agent.clone(),
    );
    let model = project.as_ref().and_then(|project| project.default_model.clone());
    let effort = project
        .as_ref()
        .and_then(|project| project.default_effort.clone());
    let can = use_agent_capability_resolution(configs, Some(&agent), model.as_deref());
    let context_windows = use_model_context_windows(configs, Some(&agent));
    let model_display_names = use_model_display_names(configs, Some(&agent));
    let model_aliases = use_model_aliases(configs, Some(&agent));
    let permissions = agents
        .iter()
        .find(|listed| listed.name == agent)
        .map_or_else(default_permissions, |listed| listed.permissions.clone());
    let (found, missing): (Vec<_>, Vec<_>) = agents.iter().partition(|agent| agent.found);
    let agent_options = if agents.is_empty() {
        vec![ComboboxOption::new(
            DEFAULT_AGENT,
            agent_display_name(Some(DEFAULT_AGENT)),
        )]
    } else {
        let all = found.into_iter().chain(missing);
        all.map(|agent| ComboboxOption::new(&agent.name, &agent.display_name))
            .collect()
    };
    let project_id = project.as_ref().map(|project| project.id.clone());
    let choose_agent = {
        let (app, project, config) = (app.clone(), project.clone(), config.clone());
        move |name: String| {
            let Some(project) = project.clone() else {
                return;
            };
            let (app, life) = (app.clone(), life.clone());
            let permission = agent_default_permission(&agents, &name);
            let changes = permission != config.agent.permission_mode;
            drop(go_on(async move {
                let projects = &app.projects;
                if projects.set_default_agent(&project.id, &name).await.is_err() {
                    return;
                }
                if changes {
                    let patch = change("agent.permissionMode", permission);
                    save_for_project(&app, update_project, &life, patch, &project.path);
                }
                if projects.set_default_model(&project.id, None).await.is_ok() {
                    drop(projects.set_default_effort(&project.id, None).await);
                }
            }));
        }
    };
    let choose_model = {
        let (app, project_id) = (app.clone(), project_id.clone());
        move |model: String| {
            if let Some(id) = &project_id {
                let model = Some(model.as_str()).filter(|model| !model.is_empty());
                drop(app.projects.set_default_model(id, model));
            }
        }
    };
    let choose_effort = {
        let app = app.clone();
        move |effort: String| {
            if let Some(id) = &project_id {
                let effort = Some(effort.as_str()).filter(|effort| !effort.is_empty());
                drop(app.projects.set_default_effort(id, effort));
            }
        }
    };
    let model_field = can.supports_model_override.then(|| {
        tile!(CardRow, "project.defaultModel", {
            ModelCombobox {
                value: model.unwrap_or_default(),
                onchange: choose_model,
                available_models: can.models,
                placeholder: t!("Agent default"),
                placeholder_variant: PlaceholderVariant::Muted,
                test_id: "project-default-model",
                onopen: move |()| app.configs.rescan_models(),
                context_windows,
                model_display_names,
                model_aliases,
            }
        })
    });
    let effort_field = (!can.effort_levels.is_empty()).then(|| {
        let options = can
            .effort_levels
            .iter()
            .map(|level| ComboboxOption::new(level, level));
        tile!(CardRow, "project.defaultEffort", {
            Combobox {
                value: effort.unwrap_or_default(),
                onchange: choose_effort,
                options: options.collect::<Vec<_>>(),
                placeholder: t!("Agent default"),
                placeholder_variant: PlaceholderVariant::Muted,
                test_id: "project-default-effort",
            }
        })
    });
    let permission_options: Vec<_> = permissions
        .iter()
        .map(|entry| ComboboxOption::new(entry.mode.as_str(), &entry.label))
        .collect();
    rsx! {
        SettingsCard {
            icon: glyph(BOT),
            label: t!("Project defaults"),
            description: t!("The agent, model and permissions new sessions start with."),
            search_ids: ids([
                "project.defaultAgent",
                "project.defaultModel",
                "project.defaultEffort",
                "agent.permissionMode",
            ]),
            {tile!(CardRow, "project.defaultAgent", {
                Combobox {
                    value: agent,
                    onchange: choose_agent,
                    options: agent_options,
                    allow_clear: false,
                    disabled: project.is_none(),
                    test_id: "project-default-agent",
                }
            })}
            {model_field}
            {effort_field}
            {tile!(CardRow, "agent.permissionMode", {
                Combobox {
                    value: config.agent.permission_mode.as_str(),
                    onchange: move |mode: String| update_project.save(change("agent.permissionMode", mode)),
                    options: permission_options,
                    allow_clear: false,
                    test_id: "agent-permission-mode",
                }
            })}
        }
    }
}

/// Saves for the project the change was made in, which may no longer be the one that shows. The panel that
/// saves for its tabs may have closed meanwhile, and the store then saves without it.
fn save_for_project(
    app: &StatsAccountsApp,
    update: ScopedUpdate,
    life: &Life,
    patch: ConfigPatch,
    project_path: &str,
) {
    if life.is_over() {
        let edit = OverrideEdit::Patch(patch);
        watch_save(app, app.configs.update_project_override(edit, Some(project_path)));
    } else {
        update.save_for(patch, Some(project_path.to_owned()));
    }
}

#[component]
pub fn AgentTab(
    config: Shared<AppConfig>,
    global_config: Shared<AppConfig>,
    agent_list: Shared<Vec<AgentDetectionInfo>>,
) -> Element {
    let app = use_stats_accounts_app();
    let project = use_settings_project();
    let mut refreshing = use_signal(|| false);
    let refresh_count = use_signal(|| 0_u32);
    let agents = use_shown_agents(&global_config, agent_list, project.as_deref(), refresh_count());
    let agent = project
        .as_ref()
        .map_or(DEFAULT_AGENT, |project| project.default_agent.as_str());
    let wsl_agents: Vec<String> = agents
        .iter()
        .filter(|agent| agent.supports_wsl_cli == Some(true))
        .map(|agent| agent.display_name.clone())
        .collect();
    let refresh = use_callback(move |()| {
        refreshing.set(true);
        let listed = app.configs.load_agent_list(Some(true));
        drop(go_on(async move {
            after(REFRESH_MS).await;
            // The original's button turns for good when the agents cannot be listed.
            if listed.await.is_ok() {
                let asked = refresh_count.try_peek().map_or(0, |count| *count);
                refresh_count.show(asked + 1);
                refreshing.show(false);
            }
        }));
    });
    // Of the tab and not of the row, which a new look for the agents can take away for a while.
    let mut copied_agent = use_signal(|| None::<String>);
    let mut copied_timer = use_hook(|| CopyValue::new(None::<Timeout>));
    let copied = use_callback(move |name: String| {
        copied_agent.set(Some(name));
        copied_timer.set(Timeout::new(COPIED_MS, move || copied_agent.show(None)));
    });
    let shown = agents.iter().filter(|listed| listed.name == agent).cloned();
    let rows = shown.map(|agent| {
        let name = agent.name.clone();
        rsx! {
            Fragment { key: "{agent.name}",
                CliPathRow {
                    agent: agent.clone(),
                    config: config.clone(),
                    wsl_agents: wsl_agents.clone(),
                    refreshing: refreshing(),
                    onrefresh: refresh,
                    copied: copied_agent.read().as_ref() == Some(&agent.name),
                    oncopied: move |()| copied.call(name.clone()),
                }
                AgentExecutionFields {
                    agent: agent.clone(),
                    config: config.clone(),
                    global_config: global_config.clone(),
                }
                AgentLaunchOptionFields { agent, global_config: global_config.clone() }
            }
        }
    });
    rsx! {
        div { class: "space-y-4",
            ProjectDefaultsCard { config: config.clone(), agents: agents.clone() }
            SettingsCard {
                icon: glyph(SQUARE_TERMINAL),
                label: t!("Agent CLI"),
                description: t!("Where the agent's command-line tool runs, and how it starts."),
                search_ids: ids([
                    "agent.cliPaths",
                    "agent.executionMode",
                    "agent.executionServerUrl",
                    "agent.executionServerAuth",
                    "agent.executionWorkingDirectory",
                    "agent.launchOptions",
                ]),
                {rows}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::join_names;

    #[test]
    fn names_are_joined_as_in_a_sentence() {
        let names = ["Claude", "Codex", "Gemini"].map(str::to_owned);
        assert_eq!(join_names(&names[..0], "and"), "");
        assert_eq!(join_names(&names[..1], "and"), "Claude");
        assert_eq!(join_names(&names[..2], "and"), "Claude and Codex");
        assert_eq!(join_names(&names, "and"), "Claude, Codex and Gemini");
    }
}
