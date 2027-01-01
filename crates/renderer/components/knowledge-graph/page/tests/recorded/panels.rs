//! The panels beside the map: what their lines say, and what each draws first.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{
    KnowledgeGraphBuildProgress, KnowledgeGraphCoverageSummary, KnowledgeGraphIndexSummary,
    KnowledgeGraphRelatedTask, Number,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::BRAIN;
use kangentic_ui_knowledge_graph::knowledge_graph_no_map::{KnowledgeGraphNoMap, NoMapMode};
use kangentic_ui_knowledge_graph::knowledge_graph_reading_notice::{
    CenteredNotice, KnowledgeGraphReadingNotice,
};
use kangentic_ui_knowledge_graph::panel::index_panel_lines::{
    IndexSourceLinesInput, build_progress_row, index_map_lines, index_source_lines,
};
use kangentic_ui_knowledge_graph::panel::knowledge_graph_source_rows::KnowledgeGraphSourceRows;
use kangentic_ui_knowledge_graph::panel::use_index_source_lines::use_index_source_lines;
use kangentic_ui_settings_panel::settings::settings_card::{CardSource, CardSourceTone};
use kangentic_ui_settings_tabs::knowledge_graph_tab::index_sources::SourceRequirements;
use kangentic_ui_stores::Shared;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cases::{ShownControls, ShownDetail, ShownPicker};
use crate::load;
use crate::markup::{assert_drawn, assert_drawn_after_a_wait, assert_drawn_with, draw_with};

fn plain(lines: &[CardSource]) -> Value {
    let plain = |line: &CardSource| {
        json!({
            "label": line.label,
            "info": line.info,
            "value": line.value,
            "tone": match line.tone {
                CardSourceTone::Neutral => "neutral",
                CardSourceTone::Ready => "ready",
                CardSourceTone::Muted => "muted",
                CardSourceTone::Caution => "caution",
            },
            "problem": line.problem,
            "percent": line.percent.map(Number::new),
            "progressLabel": line.progress_label,
            "requirement": line.requirement,
            "testId": line.test_id,
        })
    };
    lines.iter().map(plain).collect()
}

#[test]
fn what_the_sources_say() {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Requirements {
        summaries: Option<String>,
        code: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        index: KnowledgeGraphIndexSummary,
        semantic_available: bool,
        summaries_on: bool,
        code_on: bool,
        requirements: Requirements,
    }
    for case in load("index-source-lines") {
        let input: Input = case.argument(0);
        let lines = index_source_lines(&IndexSourceLinesInput {
            index: &input.index,
            semantic_available: input.semantic_available,
            summaries_on: input.summaries_on,
            code_on: input.code_on,
            requirements: &SourceRequirements {
                summaries: input.requirements.summaries,
                code: input.requirements.code,
            },
        });
        case.assert_returns(&plain(&lines));
    }
}

#[test]
fn what_only_a_map_says() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Input {
        edge_count: usize,
        coverage: KnowledgeGraphCoverageSummary,
        storage_bytes: Number,
    }
    for case in load("index-map-lines") {
        let input: Input = case.argument(0);
        let lines = index_map_lines(input.edge_count, &input.coverage, input.storage_bytes);
        case.assert_returns(&plain(&lines));
    }
}

#[test]
fn how_far_a_build_is() {
    for case in load("build-progress-row") {
        let progress: Option<KnowledgeGraphBuildProgress> = case.argument(0);
        let row = build_progress_row(progress.as_ref());
        case.assert_returns(
            &json!({ "label": row.label, "value": row.value, "percent": row.percent }),
        );
    }
}

#[test]
fn what_settings_let_the_sources_say() {
    let index: KnowledgeGraphIndexSummary = serde_json::from_value(json!({
        "corpora": [{ "corpus": "conversation", "documents": 1005, "chunks": 1000, "embeddedChunks": 405, "embeds": true }],
        "summaries": load("index-source-lines")[0].argument::<Value>(0)["index"]["summaries"],
        "storageBytes": 0,
    }))
    .unwrap();
    for case in load("use-index-source-lines") {
        let semantic_available: bool = case.argument(1);
        let seen = Rc::new(RefCell::new(Value::Null));
        let (index, tell) = (index.clone(), Rc::clone(&seen));
        draw_with(case.argument(0), move || {
            tell.replace(plain(&use_index_source_lines(&index, semantic_available)));
            rsx! {}
        });
        case.assert_returns(&*seen.borrow());
    }
}

/// What the Settings are for the panels: everything the index needs is chosen.
fn ready() -> Value {
    load("use-index-source-lines")[1].argument(0)
}

#[test]
fn the_cards_beside_the_map() {
    for case in load("controls") {
        let given: Value = case.argument(0);
        assert_drawn_with(&case, ready(), move || {
            rsx! {
                ShownControls { given: given.clone(), ontell: |_| {} }
            }
        });
    }
}

#[test]
fn what_is_selected() {
    for case in load("node-detail") {
        let (given, has): (Value, Vec<String>) = (case.argument(0), case.argument(1));
        assert_drawn(&case, move || {
            rsx! {
                ShownDetail { given: given.clone(), has: has.clone(), ontell: |_| {} }
            }
        });
    }
}

#[test]
fn which_projects_show() {
    for case in load("projects-picker") {
        let (projects, open_project_id): (Value, Value) = (case.argument(0), case.argument(1));
        let (selected_ids, pending_ids): (Vec<String>, Vec<String>) =
            (case.argument(2), case.argument(3));
        assert_drawn(&case, move || {
            rsx! {
                ShownPicker {
                    projects: projects.clone(),
                    open_project_id: open_project_id.clone(),
                    selected_ids: selected_ids.clone(),
                    pending_ids: pending_ids.clone(),
                    ontell: |_| {},
                }
            }
        });
    }
}

#[test]
fn the_tasks_of_an_answer() {
    for case in load("source-rows") {
        let rows = Shared::new(case.argument::<Vec<KnowledgeGraphRelatedTask>>(0));
        let (collapsed, closed): (bool, Vec<String>) = (case.argument(1), case.argument(2));
        assert_drawn(&case, move || {
            let closed = closed.clone();
            rsx! {
                KnowledgeGraphSourceRows {
                    rows: rows.clone(),
                    collapsed,
                    onopentask: |_| {},
                    can_open_task: move |task: KnowledgeGraphRelatedTask| !closed.contains(&task.key),
                    onreveal: |()| {},
                }
            }
        });
    }
}

#[test]
fn without_a_map() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Given {
        mode: String,
        building: bool,
        build_progress: Option<KnowledgeGraphBuildProgress>,
        index: KnowledgeGraphIndexSummary,
        has_picker: bool,
        has_settings: bool,
    }
    for case in load("no-map") {
        let given: Given = case.argument(0);
        let mode = match given.mode.as_str() {
            "off" => NoMapMode::Off,
            "pending" => NoMapMode::Pending,
            _ => NoMapMode::Unsupported,
        };
        assert_drawn_with(&case, case.argument(1), move || {
            rsx! {
                KnowledgeGraphNoMap {
                    mode,
                    building: given.building,
                    build_progress: given.build_progress,
                    index: given.index.clone(),
                    projects_picker: given.has_picker.then(|| rsx! { p { "picker" } }),
                    onopensettings: given.has_settings.then(|| EventHandler::new(|()| {})),
                }
            }
        });
    }
}

#[test]
fn notices() {
    for case in load("notices") {
        let name: String = case.argument(0);
        if name == "reading after a wait" {
            assert_drawn_after_a_wait(&case, || {
                rsx! {
                    KnowledgeGraphReadingNotice {}
                }
            });
            continue;
        }
        assert_drawn(&case, move || match name.as_str() {
            "reading" => rsx! {
                KnowledgeGraphReadingNotice {}
            },
            _ => rsx! {
                CenteredNotice {
                    icon: rsx! {
                        Icon { icon: BRAIN, size: 22.0 }
                    },
                    title: "A <title>",
                    body: "Its text.",
                }
            },
        });
    }
}
