use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::stop;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;

use super::command_terminal_summary_label::command_terminal_summary_label;
use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;

const fn tone_name(tone: CommandTerminalTone) -> &'static str {
    match tone {
        CommandTerminalTone::Rest => "rest",
        CommandTerminalTone::Thinking => "thinking",
        CommandTerminalTone::Idle => "idle",
    }
}

/// The running Command Terminals of a project. A press opens them.
#[component]
pub fn SidebarCommandTerminalIndicator(
    project_id: String,
    project_name: String,
    count: usize,
    tone: CommandTerminalTone,
    onopen: EventHandler<String>,
) -> Element {
    let app = use_sidebar_app();
    if count == 0 {
        return VNode::empty();
    }
    let label = command_terminal_summary_label(count, tone);
    let tone_class = match tone {
        CommandTerminalTone::Thinking => "text-active",
        CommandTerminalTone::Idle => "text-attention",
        CommandTerminalTone::Rest => "text-fg-muted",
    };
    let name = t!(
        "{projectName}: {label}",
        projectName = &project_name,
        label = &label
    );
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| {
                let opened = project_id.clone();
                let icon = app
                    .elsewhere
                    .command_terminal_icon(tone, 16.0, format!("project-terminal-icon-{project_id}"));
                rsx! {
                    button {
                        r#type: "button",
                        onpointerdown: move |event| stop(&event),
                        onclick: move |event| {
                            stop(&event);
                            onopen.call(opened.clone());
                        },
                        class: "-mx-0.5 flex-shrink-0 flex items-center gap-1 rounded px-0.5 text-[11px] tabular-nums outline-none transition-colors hover:bg-surface-hover/60 {tone_class}",
                        "aria-label": name.clone(),
                        "data-testid": "project-terminals-{project_id}",
                        "data-activity": tone_name(tone),
                        "data-count": "{count}",
                        ..tip,
                        {icon}
                        span {
                            class: "flex items-center justify-center min-w-[1ch] font-semibold",
                            height: "16px",
                            "{count}"
                        }
                    }
                }
            },
        }
    }
}
