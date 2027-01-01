//! What the map is given, as a walk or a recording writes it. The tests use it too.

use std::collections::{HashMap, HashSet};

use indexmap::IndexSet;
use kangentic_shared_types::KnowledgeGraphGranularity;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::color_mode_availability::KnowledgeGraphColorMode;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::compose_islands::Island;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::knowledge_graph_scene::ViewportInsets;
use serde::Deserialize;

#[derive(Debug, Deserialize, Clone, Copy)]
pub struct Insets {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

impl From<Insets> for ViewportInsets {
    fn from(insets: Insets) -> Self {
        Self {
            left: insets.left,
            right: insets.right,
            top: insets.top,
            bottom: insets.bottom,
        }
    }
}

/// What is not there has the original's default.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MapLook {
    pub selected_index: Option<usize>,
    color_mode: String,
    pub granularity: KnowledgeGraphGranularity,
    pub islands: Option<Vec<Island>>,
    pub show_edges: bool,
    pub show_labels: bool,
    pub show_titles: bool,
    pub highlighted: Option<IndexSet<usize>>,
    pub ringed: Option<HashSet<usize>>,
    strengths: Option<Vec<(usize, f64)>>,
    pub chrome_insets: Option<Insets>,
    pub framing_indices: Option<Vec<usize>>,
    pub focus_indices: Option<Vec<usize>>,
    pub world_extent: f64,
    pub reset_keeps_selection: bool,
    pub camera_memory_key: Option<String>,
}

impl Default for MapLook {
    fn default() -> Self {
        Self {
            selected_index: None,
            color_mode: "cluster".to_owned(),
            granularity: KnowledgeGraphGranularity::Balanced,
            islands: None,
            show_edges: true,
            show_labels: true,
            show_titles: true,
            highlighted: None,
            ringed: None,
            strengths: None,
            chrome_insets: None,
            framing_indices: None,
            focus_indices: None,
            world_extent: 1.0,
            reset_keeps_selection: false,
            camera_memory_key: None,
        }
    }
}

impl MapLook {
    pub fn color_mode(&self) -> KnowledgeGraphColorMode {
        match self.color_mode.as_str() {
            "recency" => KnowledgeGraphColorMode::Recency,
            "outcome" => KnowledgeGraphColorMode::Outcome,
            "size" => KnowledgeGraphColorMode::Size,
            "duration" => KnowledgeGraphColorMode::Duration,
            "cost" => KnowledgeGraphColorMode::Cost,
            _ => KnowledgeGraphColorMode::Cluster,
        }
    }

    pub fn strengths(&self) -> Option<HashMap<usize, f64>> {
        Some(self.strengths.as_ref()?.iter().copied().collect())
    }
}
