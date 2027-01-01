use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::viewer_protocol::{ViewerPressedTool, ViewerTool};
use kangentic_ui_common::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{IconData, LINE_SQUIGGLE, SQUARE_MOUSE_POINTER};

use super::agent::artifact_tool_choice::{artifact_tool_key, next_artifact_tool};
use super::floating_pill_classes::FLOAT_SURFACE_CLASS;

/// The tools that mark a place on a canvas.
#[component]
pub fn ArtifactToolbar(tool: ViewerTool, ontool: EventHandler<ViewerTool>) -> Element {
    rsx! {
        div {
            role: "group",
            "aria-label": t!("Canvas tools"),
            class: "pointer-events-auto flex w-fit items-stretch justify-self-start overflow-hidden rounded-lg border border-transparent {FLOAT_SURFACE_CLASS} has-[:focus-visible]:border-accent",
            "data-testid": "artifact-tools",
            ToolButton {
                tool,
                pressed: ViewerPressedTool::Draw,
                icon: LINE_SQUIGGLE,
                word: t!("Draw", context: "canvas tool"),
                ontool,
                test_id: "artifact-tool-draw",
            }
            span { class: "w-px bg-edge", "aria-hidden": "true" }
            ToolButton {
                tool,
                pressed: ViewerPressedTool::Select,
                icon: SQUARE_MOUSE_POINTER,
                word: t!("Select", context: "canvas tool"),
                ontool,
                test_id: "artifact-tool-select",
            }
        }
    }
}

#[component]
fn ToolButton(
    tool: ViewerTool,
    pressed: ViewerPressedTool,
    icon: IconData,
    word: String,
    ontool: EventHandler<ViewerTool>,
    test_id: &'static str,
) -> Element {
    let lit = tool == ViewerTool::from(pressed);
    let class = if lit {
        "flex h-8 items-center gap-1.5 px-[11px] text-xs outline-none transition-colors bg-surface-hover text-fg"
    } else {
        "flex h-8 items-center gap-1.5 px-[11px] text-xs outline-none transition-colors text-fg-muted hover:bg-surface-hover/50 hover:text-fg-tertiary focus-visible:bg-surface-hover/50"
    };
    rsx! {
        Tooltip {
            label: word.clone(),
            keys: artifact_tool_key(pressed),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onmousedown: move |event| event.prevent_default(),
                    onclick: move |_| ontool.call(next_artifact_tool(tool, pressed)),
                    "aria-label": word.clone(),
                    "aria-pressed": lit.to_string(),
                    class,
                    "data-testid": test_id,
                    ..tip,
                    Icon { icon: icon.clone(), size: 14.0 }
                    {word.clone()}
                }
            },
        }
    }
}
