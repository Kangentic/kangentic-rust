//! Running an agent on a server: `agent-execution-fields.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{
    AgentDetectionInfo, AgentExecutionServer, AgentExecutionServerAuth, AgentProjectExecution,
    AgentProjectExecutionMode, AgentRemoteExecutionInfoAuthKind, AppConfig, OrUnknown,
    RemoteServerStatus, SecretValue,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::asking::{Show as _, ask, go_on};
use kangentic_ui_common::badges::optional_tag::OptionalTag;
use kangentic_ui_common::controls::segmented_control::SegmentedControlOption;
use kangentic_ui_kit::icon::{CHECK, CIRCLE_EXCLAMATION_POINT, LOADER_CIRCLE, SIGNAL};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardChoiceRow, CardRow, CardTile};
use kangentic_ui_settings_panel::settings::shared::INPUT_CLASS;
use kangentic_ui_stores::Shared;
use kangentic_window_api::messages::agents::ProbeExecutionServer;
use serde_json::json;

use crate::fields::tile::{change, choice, filled, tile, typed};

/// What the server said to the last test, at the end of the line of its address.
fn probe_status(status: RemoteServerStatus) -> Element {
    match status {
        RemoteServerStatus::Reachable { version, .. } => rsx! {
            span { class: "text-xs flex items-center gap-1 text-active",
                Icon { icon: CHECK, size: 13.0 }
                {version.and_then(filled).map_or_else(|| t!("Reachable"), |version| format!("v{version}"))}
            }
        },
        RemoteServerStatus::NotReachable { reason, .. } => rsx! {
            Tooltip {
                label: reason,
                draw: |tip: Vec<Attribute>| rsx! {
                    span { class: "text-xs flex items-center gap-1 text-attention", ..tip,
                        Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 13.0 }
                        {t!("Unreachable")}
                    }
                },
            }
        },
    }
}

/// Nothing for an agent that only runs where the project is.
#[component]
pub fn AgentExecutionFields(
    agent: AgentDetectionInfo,
    config: Shared<AppConfig>,
    global_config: Shared<AppConfig>,
) -> Element {
    let core = use_core();
    let update_global = use_scoped_update(SettingScope::Global);
    let update_project = use_scoped_update(SettingScope::Project);
    let mut probing = use_signal(|| false);
    let probe_result = use_signal(|| None::<RemoteServerStatus>);
    let Some(remote) = agent.remote_execution else {
        return VNode::empty();
    };
    let name = agent.name;
    let servers = &global_config.agent.execution_servers;
    let server = servers.get(&name).cloned().unwrap_or(AgentExecutionServer {
        url: None,
        auth: AgentExecutionServerAuth::None,
    });
    let usages = &config.agent.execution;
    let usage = usages.get(&name).cloned().unwrap_or(AgentProjectExecution {
        mode: AgentProjectExecutionMode::Local.into(),
        working_directory: None,
    });
    // One that a hand edit left without its name or its password shows the other, and is saved without it.
    let stored = Some(json!(server.auth)).filter(|auth| auth["kind"] == "basic");
    let auth = stored.unwrap_or_else(|| json!({ "kind": "basic", "username": "", "password": "" }));
    let part = |name: &str| auth[name].as_str().map(str::to_owned);
    let (username, password) = (part("username"), part("password"));
    // The maps are saved whole, with what the other agents have.
    let save_server = {
        let (servers, name) = (servers.clone(), name.clone());
        move |server: AgentExecutionServer| {
            let mut servers = servers.clone();
            servers.insert(name.clone(), server);
            update_global.save(change("agent.executionServers", servers));
        }
    };
    let save_usage = {
        let (usages, name) = (usages.clone(), name.clone());
        move |usage: AgentProjectExecution| {
            let mut usages = usages.clone();
            usages.insert(name.clone(), usage);
            update_project.save(change("agent.execution", usages));
        }
    };
    let save_auth = {
        let (save_server, server) = (save_server.clone(), server.clone());
        let auth = SecretValue(auth);
        move |part: &str, event: &FormEvent, shown: Option<&str>| {
            let SecretValue(mut auth) = auth.clone();
            auth[part] = json!(shown.map_or_else(|| event.value(), |shown| typed(event, shown)));
            let auth = serde_json::from_value(auth.clone())
                .unwrap_or(AgentExecutionServerAuth::Unknown(SecretValue(auth)));
            save_server(AgentExecutionServer {
                auth,
                ..server.clone()
            });
        }
    };
    let probe = {
        let agent_name = name.clone();
        move |_| {
            probing.set(true);
            let (core, agent_name) = (core.clone(), agent_name.clone());
            drop(go_on(async move {
                match ask(&core, ProbeExecutionServer { agent_name }).await {
                    Ok(status) => probe_result.show(Some(status)),
                    Err(error) => tracing::warn!(?error, "the server could not be tested"),
                }
                probing.show(false);
            }));
        }
    };
    let mode = |mode: AgentProjectExecutionMode, label: String| SegmentedControlOption {
        test_id: Some(format!("execution-mode-{name}-{}", mode.as_str())),
        ..choice::<OrUnknown<AgentProjectExecutionMode>>(mode, label, None)
    };
    let modes = vec![
        mode(
            AgentProjectExecutionMode::Local,
            t!("Local", context: "execution mode"),
        ),
        mode(
            AgentProjectExecutionMode::Remote,
            t!("Remote", context: "execution mode"),
        ),
    ];
    let test_id = |part: &str| format!("execution-{part}-{name}");
    let execution = setting_props!("agent.executionMode");
    let directory = setting_props!("agent.executionWorkingDirectory");
    let url = server.url.clone().unwrap_or_default();
    let working_directory = usage.working_directory.clone().unwrap_or_default();
    rsx! {
        CardChoiceRow {
            search_id: execution.search_id,
            label: t!("{displayName} execution", displayName = &agent.display_name),
            description: execution.description,
            options: modes,
            value: usage.mode.clone(),
            onchange: {
                let (save_usage, usage) = (save_usage.clone(), usage.clone());
                move |mode| save_usage(AgentProjectExecution { mode, ..usage.clone() })
            },
            test_id: test_id("mode"),
        }
        if usage.mode == AgentProjectExecutionMode::Remote {
            {tile!(CardRow, "agent.executionServerUrl", {
                trailing: probe_result().map(probe_status),
                div { class: "flex gap-2",
                    // Saved with each letter, because the button beside it reads what is saved.
                    input {
                        r#type: "text",
                        value: url.clone(),
                        oninput: {
                            let (save_server, server, url) = (save_server.clone(), server.clone(), url.clone());
                            move |event: FormEvent| save_server(AgentExecutionServer {
                                url: filled(typed(&event, &url)),
                                ..server.clone()
                            })
                        },
                        placeholder: remote.url_placeholder.clone(),
                        class: "{INPUT_CLASS} flex-1",
                        "data-testid": test_id("server-url"),
                    }
                    button {
                        r#type: "button",
                        onclick: probe,
                        disabled: probing() || url.is_empty(),
                        class: "shrink-0 flex items-center gap-1.5 px-3 py-1.5 text-xs rounded border border-edge-input bg-surface-hover text-fg-secondary hover:text-fg disabled:opacity-50 disabled:cursor-not-allowed",
                        "data-testid": test_id("test-connection"),
                        if probing() {
                            Icon { icon: LOADER_CIRCLE, size: 13.0, class: "animate-spin" }
                        } else {
                            Icon { icon: SIGNAL, size: 13.0 }
                        }
                        {t!("Test connection")}
                    }
                }
            })}
            if remote.auth_kind == AgentRemoteExecutionInfoAuthKind::Basic {
                {tile!(CardRow, "agent.executionServerAuth", {
                    label_trailing: rsx! {
                        OptionalTag {}
                    },
                    div { class: "flex gap-2",
                        input {
                            r#type: "text",
                            value: username.clone(),
                            oninput: {
                                let save_auth = save_auth.clone();
                                let username = username.clone();
                                move |event: FormEvent| save_auth("username", &event, username.as_deref())
                            },
                            placeholder: t!("Username"),
                            class: "{INPUT_CLASS} flex-1",
                            "data-testid": test_id("server-username"),
                        }
                        input {
                            r#type: "password",
                            value: password.clone(),
                            oninput: {
                                let save_auth = save_auth.clone();
                                let password = password.clone();
                                move |event: FormEvent| save_auth("password", &event, password.as_deref())
                            },
                            placeholder: t!("Password"),
                            class: "{INPUT_CLASS} flex-1",
                            "data-testid": test_id("server-password"),
                        }
                    }
                })}
            }
            CardRow {
                search_id: directory.search_id,
                label: t!("Server working directory"),
                description: directory.description,
                label_trailing: rsx! {
                    OptionalTag {}
                },
                input {
                    r#type: "text",
                    value: working_directory.clone(),
                    oninput: {
                        let usage = usage.clone();
                        move |event: FormEvent| save_usage(AgentProjectExecution {
                            working_directory: filled(typed(&event, &working_directory)),
                            ..usage.clone()
                        })
                    },
                    placeholder: "/home/dev/project",
                    class: INPUT_CLASS,
                    "data-testid": test_id("working-directory"),
                }
            }
            if let Some(caveat) = remote.remote_mode_caveat.and_then(filled) {
                CardTile { class: "text-xs text-fg-faint", {caveat} }
            }
        }
    }
}
