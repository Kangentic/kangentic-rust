//! Which projects the map shows and a question is asked across: `KnowledgeGraphProjectsPicker.tsx`.

use std::collections::HashSet;

use dioxus::prelude::*;
use kangentic_i18n::{Locale, format_number, t};
use kangentic_shared_content::retrieval::index_summary::is_indexed_project;
use kangentic_shared_types::{KnowledgeGraphProjectSummary, Number};
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::pickers::projects_picker::{ProjectsPicker, ProjectsPickerItem};
use kangentic_ui_stores::Shared;

/// A count is a whole number that fits. `as` cuts a stray one off at the ends.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "see above"
)]
fn whole(count: Number) -> u32 {
    count.get() as u32
}

fn item_of(project: &KnowledgeGraphProjectSummary) -> ProjectsPickerItem {
    let written = |count: Number| format_number(Locale::En, count.get());
    ProjectsPickerItem {
        id: project.id.clone(),
        name: project.name.clone(),
        last_activity_ms: project.last_activity_ms.map(Number::get),
        count: Some(whole(project.conversations)),
        count_tip: Some(t!(
            "{conversationCount} conversations, {taskRecordCount} task records",
            conversationCount = written(project.conversations),
            taskRecordCount = written(project.task_records)
        )),
    }
}

#[component]
pub fn KnowledgeGraphProjectsPicker(
    projects: Shared<Vec<KnowledgeGraphProjectSummary>>,
    #[props(!optional)] open_project_id: Option<String>,
    /// The open project when none was chosen.
    selected_ids: Vec<String>,
    /// The chosen ones with no map yet.
    pending_ids: Vec<String>,
    onchange: EventHandler<Vec<String>>,
) -> Element {
    let is_indexed =
        |project: &&KnowledgeGraphProjectSummary| is_indexed_project(project.conversations);
    let indexed: HashSet<String> = projects
        .iter()
        .filter(is_indexed)
        .map(|project| project.id.clone())
        .collect();
    rsx! {
        ProjectsPicker {
            projects: projects.iter().map(item_of).collect::<Vec<_>>(),
            open_project_id,
            selected_ids,
            onchange,
            is_selectable: Some(Draw::from(move |project: ProjectsPickerItem| indexed.contains(&project.id))),
            unselectable_label: t!("Not indexed"),
            unselectable_tip: t!("Nothing indexed yet, so there is no map to draw"),
            pending_ids,
            pending_label: t!("Building"),
            test_id_prefix: "knowledge-graph-projects",
        }
    }
}
