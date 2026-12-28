use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::monitor;
use kangentic_shared_types::Task;

use super::app::use_pop_out_app;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

/// A task of any project, on the board or not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PopOutTaskRow {
    pub task: Option<Shared<Task>>,
    pub project_path: Option<String>,
    pub is_loading: bool,
}

/// Reads a task once. Without a task id there is nothing to read.
#[must_use]
pub fn use_pop_out_task_row(project_id: &str, task_id: Option<&str>) -> PopOutTaskRow {
    let app = use_pop_out_app();
    let mut settled = use_signal(|| None::<((String, Option<String>), PopOutTaskRow)>);
    let key = (project_id.to_owned(), task_id.map(str::to_owned));
    use_effect_on(key.clone(), move |key| {
        let life = Life::default();
        let of = key.clone();
        if let (project_id, Some(task_id)) = key.clone() {
            let answer = app.ask(monitor::GetTaskDetail {
                project_id,
                task_id,
            });
            let life = life.clone();
            drop(app.start(async move {
                let row = match answer.await {
                    Ok(Some(bundle)) => PopOutTaskRow {
                        task: Some(bundle.task.into()),
                        project_path: Some(bundle.project_path),
                        is_loading: false,
                    },
                    Ok(None) => PopOutTaskRow::default(),
                    Err(error) => {
                        tracing::warn!(error = error.message, "a task could not be read");
                        PopOutTaskRow::default()
                    }
                };
                if !life.is_over() {
                    settled.set(Some((of, row)));
                }
            }));
        }
        life.end_on_drop()
    });
    if task_id.is_none() {
        return PopOutTaskRow::default();
    }
    match &*settled.read() {
        Some((of, row)) if *of == key => row.clone(),
        _ => PopOutTaskRow {
            is_loading: true,
            ..PopOutTaskRow::default()
        },
    }
}
