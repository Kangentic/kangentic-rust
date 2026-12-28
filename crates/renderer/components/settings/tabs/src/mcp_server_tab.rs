//! Kangentic's own server for agents, and its tools: `McpServerTab.tsx`.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::mcp_server::CheckConnection;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;
use kangentic_shared_types::{AppConfig, Is, McpConnectionCheck, McpServerCheckConnectionOptions};
use kangentic_ui_backlog::asking::{Show as _, ask, go_on};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::setting_text::SETTING_LABEL_CLASS;
use kangentic_ui_kit::icon::{CHECK, CIRCLE_EXCLAMATION_POINT, LOADER_CIRCLE, PLUG, SIGNAL};
use kangentic_ui_kit::link::Core;
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::mcp_tool_manifest::{
    MCP_TOOL_MANIFEST, McpToolCategory, McpToolManifestEntry, mcp_tool_docs_url,
};
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardGroupTile, CardTile, SettingsCard};
use kangentic_ui_settings_panel::settings::settings_search::use_setting_visible;
use kangentic_ui_settings_panel::settings::shared::ReportedError;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use crate::tile::{glyph, ids, saves, tile};

/// A check that could not be made is a failed one.
async fn check_connection(core: &Core, explicit: bool) -> McpConnectionCheck {
    let options = Some(McpServerCheckConnectionOptions {
        explicit: Some(explicit),
    });
    let answer = ask(core, CheckConnection { options }).await;
    answer.unwrap_or_else(|error| McpConnectionCheck::NotConnected {
        connected: Is,
        error: rejection_message(&error).to_owned(),
    })
}

/// Whether the row was there at the last drawing, and whether a check is under way.
struct Checks {
    was_visible: Cell<bool>,
    is_checking: Cell<bool>,
}

/// Checks by itself each time it comes into view.
#[component]
fn McpConnectionRow() -> Element {
    let core = use_core();
    let setting = setting_props!("mcpServer.connection");
    let visible = use_setting_visible(Some(setting.search_id));
    let mut result = use_signal(|| None::<McpConnectionCheck>);
    let redraw = use_hook(schedule_update);
    let checks = use_hook(|| {
        Rc::new(Checks {
            was_visible: Cell::new(visible),
            is_checking: Cell::new(visible),
        })
    });
    if checks.was_visible.replace(visible) != visible {
        checks.is_checking.set(visible);
    }
    use_effect_on(visible, {
        let (core, checks, redraw) = (core.clone(), Rc::clone(&checks), redraw.clone());
        move |visible: &bool| {
            if !*visible {
                return None;
            }
            let life = Life::default();
            let asked = life.clone();
            spawn(async move {
                let answer = check_connection(&core, false).await;
                if !asked.is_over() {
                    result.set(Some(answer));
                    checks.is_checking.set(false);
                    redraw();
                }
            });
            Some(life.end_on_drop())
        }
    });
    if !visible {
        return VNode::empty();
    }
    let is_checking = checks.is_checking.get();
    let test_connection = move |_| {
        checks.is_checking.set(true);
        redraw();
        let (core, checks, redraw) = (core.clone(), Rc::clone(&checks), redraw.clone());
        drop(go_on(async move {
            let answer = check_connection(&core, true).await;
            checks.is_checking.set(false);
            result.show(Some(answer));
            redraw();
        }));
    };
    let result = result();
    let status = result.as_ref().map(|result| match result {
        McpConnectionCheck::Connected { .. } => rsx! {
            span {
                class: "flex items-center gap-1 text-xs text-active",
                "data-testid": "mcp-connection-status",
                Icon { icon: CHECK, size: 13.0, "aria-hidden": "true" }
                {t!("Connected", context: "connection state")}
            }
        },
        McpConnectionCheck::NotConnected { .. } => rsx! {
            span {
                class: "flex items-center gap-1 text-xs text-attention",
                "data-testid": "mcp-connection-status",
                Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 13.0, "aria-hidden": "true" }
                {t!("Failed", context: "connection state")}
            }
        },
    });
    rsx! {
        CardTile { class: "flex flex-col gap-1.5", test_id: "setting-row-{setting.search_id}",
            div { class: "flex items-center gap-3",
                span { class: SETTING_LABEL_CLASS, {setting.label} }
                div { class: "ml-auto flex flex-shrink-0 items-center gap-3",
                    {status}
                    button {
                        r#type: "button",
                        onclick: test_connection,
                        disabled: is_checking,
                        class: "flex flex-shrink-0 items-center gap-1.5 rounded border border-edge-input bg-surface-hover px-3 py-1.5 text-xs text-fg-secondary hover:text-fg disabled:cursor-not-allowed disabled:opacity-50",
                        "data-testid": "mcp-connection-test",
                        if is_checking {
                            Icon { icon: LOADER_CIRCLE, size: 13.0, class: "animate-spin", "aria-hidden": "true" }
                        } else {
                            Icon { icon: SIGNAL, size: 13.0, "aria-hidden": "true" }
                        }
                        {t!("Test connection")}
                    }
                }
            }
            if let Some(McpConnectionCheck::NotConnected { error, .. }) = result {
                ReportedError { error, test_id: "mcp-connection-error" }
            }
        }
    }
}

/// A tool, which opens its part of the documentation.
#[component]
fn ToolCell(tool: &'static McpToolManifestEntry) -> Element {
    let core = use_core();
    rsx! {
        Tooltip {
            label: tool.label,
            detail: t!("{blurb}. Opens the docs page.", blurb = tool.blurb),
            draw: move |tip: Vec<Attribute>| {
                let core = core.clone();
                rsx! {
                    button {
                        r#type: "button",
                        "data-testid": "mcp-tool-cell",
                        onclick: move |_| open_external(&core, mcp_tool_docs_url(tool.name)),
                        class: "block w-full cursor-pointer truncate rounded bg-edge-input/35 px-1.5 py-1 text-left text-xs text-fg-secondary transition-colors hover:bg-edge-input/70 hover:text-fg",
                        ..tip,
                        {tool.label}
                    }
                }
            },
        }
    }
}

#[component]
pub fn McpServerTab(global_config: Shared<AppConfig>) -> Element {
    let update_global = use_scoped_update(SettingScope::Global);
    let enabled = global_config.mcp_server.enabled;
    let mut closed_groups = use_signal(|| {
        let categories = McpToolCategory::ALL.into_iter();
        categories
            .filter(|category| category.starts_closed())
            .collect::<Vec<_>>()
    });
    let mut toggle_group = move |category: McpToolCategory| {
        let mut closed = closed_groups.write();
        match closed.iter().position(|of| *of == category) {
            Some(place) => drop(closed.remove(place)),
            None => closed.push(category),
        }
    };
    let groups = McpToolCategory::ALL.into_iter().filter_map(|category| {
        let tools = MCP_TOOL_MANIFEST
            .iter()
            .filter(|tool| tool.category == category);
        let tools: Vec<_> = tools.collect();
        (!tools.is_empty()).then_some((category, tools))
    });
    let groups = rsx! {
        for (category , tools) in groups {
            CardGroupTile {
                key: "{category.as_str()}",
                label: category.label().show(),
                count: tools.len(),
                open: !closed_groups.read().contains(&category),
                ontoggle: move |()| toggle_group(category),
                test_id: "mcp-tool-group-{category.as_str()}",
                ul { class: "grid grid-cols-3 gap-1",
                    for tool in tools {
                        li { key: "{tool.name}", class: "min-w-0",
                            ToolCell { tool }
                        }
                    }
                }
            }
        }
    };
    tile!(SettingsCard, "mcpServer.enabled", {
        icon: glyph(PLUG),
        search_ids: ids(["mcpServer.connection"]),
        info: t!("Each agent session gets a local MCP server and discovers these tools on its own. Tasks an agent creates appear on the board with a toast."),
        checked: enabled,
        onchange: saves(update_global, "mcpServer.enabled"),
        if enabled {
            McpConnectionRow {}
            {groups}
        }
    })
}
