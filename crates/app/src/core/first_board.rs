//! Everything the first board asks for, read in one piece of work.

use kangentic_artifact_viewer::bridge::messages::{
    app, automations, board_config, config, project_groups, projects as project_messages, swimlanes,
    tasks as task_messages,
};
use kangentic_core_link::Request;

use super::desk::{Desk, Result};
use super::{columns, projects, settings, tasks};
use crate::messages::{AskFirstBoard, FirstBoard, Ready};
use crate::start_list::FINISHED_ON_FIRST_BOARD;

/// The answer the message gets by itself. One that fails is left out, and the page hears why when it asks.
fn ready<R: Request>(
    desk: &Desk,
    work: impl FnOnce(&Desk, R) -> Result<R::Answer>,
    asked: R,
) -> Option<Ready> {
    let params = serde_json::to_value(&asked).ok()?;
    let answer = serde_json::to_value(work(desk, asked).ok()?).ok()?;
    let name = R::NAME.to_owned();
    Some(Ready { name, params, answer })
}

fn version(_: &Desk, _: app::GetVersion) -> Result<String> {
    Ok(env!("CARGO_PKG_VERSION").to_owned())
}

/// Its questions are those of `start_list::FIRST_BOARD`, with the parameters the page's stores send.
pub fn read(desk: &Desk, _: AskFirstBoard) -> Result<FirstBoard> {
    // First, so that a change after it shows.
    let pushes = desk.pushes.count();
    let project_id = desk.current()?.map(|project| project.id);
    let archive = task_messages::ListArchivedPreview {
        limit: FINISHED_ON_FIRST_BOARD.into(),
    };
    let answers = [
        ready(desk, settings::get, config::Get { project_id: None }),
        ready(desk, settings::get_global, config::GetGlobal {}),
        ready(desk, version, app::GetVersion {}),
        ready(desk, projects::list, project_messages::List {}),
        ready(desk, projects::current, project_messages::GetCurrent {}),
        ready(desk, projects::list_groups, project_groups::List {}),
        ready(desk, tasks::list, task_messages::List { swimlane_id: None }),
        ready(desk, tasks::list_archived_preview, archive),
        ready(desk, columns::list, swimlanes::List { project_id: None }),
        ready(
            desk,
            columns::list_automations,
            automations::List {
                project_id: project_id.clone(),
            },
        ),
        ready(
            desk,
            settings::profiles,
            board_config::GetBoardProfiles { project_id },
        ),
        ready(desk, settings::shortcuts, board_config::GetShortcuts {}),
    ];
    Ok(FirstBoard {
        pushes,
        answers: answers.into_iter().flatten().collect(),
    })
}
