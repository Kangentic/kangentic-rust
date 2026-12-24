//! The graph's two ways into its settings: `open-knowledge-graph-settings.ts`.

use kangentic_ui_common::page::{document, next_frame};
use kangentic_ui_stores::config::Configs;
use web_sys::{ScrollIntoViewOptions, ScrollLogicalPosition};

const ANSWER_AGENT_ROW_SELECTOR: &str = r#"[data-testid="setting-row-knowledgeGraph.agent"]"#;
const REVEAL_FRAME_BUDGET: u32 = 30;

/// Opens the settings at the Knowledge Graph tab. The panel opens on the tab it was left on, so that comes first.
pub fn open_knowledge_graph_settings(configs: &Configs) {
    drop(configs.set(|state| state.set_last_settings_tab("knowledgeGraph")));
    configs.set_settings_open(true);
}

/// Opens the same tab with its Agent row in view, for a question the graph has no agent or no model for.
pub fn open_answer_agent_settings(configs: &Configs) {
    open_knowledge_graph_settings(configs);
    reveal_soon(REVEAL_FRAME_BUDGET);
}

/// The row is there once the panel is. With semantic search off it never is.
fn reveal_soon(frames_left: u32) {
    next_frame(move || {
        let row = document()
            .and_then(|document| document.query_selector(ANSWER_AGENT_ROW_SELECTOR).ok())
            .flatten();
        if let Some(row) = row {
            let options = ScrollIntoViewOptions::new();
            options.set_block(ScrollLogicalPosition::Center);
            row.scroll_into_view_with_scroll_into_view_options(&options);
        } else if frames_left > 1 {
            reveal_soon(frames_left - 1);
        }
    });
}
