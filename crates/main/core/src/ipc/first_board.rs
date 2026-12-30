//! What the first board asks for, so that one message can answer all of it.

use futures_util::future::LocalBoxFuture;
use kangentic_artifact_viewer::bridge::messages::{
    app, automations, board_config, config, project_groups, projects, swimlanes, tasks,
};
use kangentic_core_link::Request;
use kangentic_ipc_handlers::register_all::messages::Answering;
use serde_json::value::to_raw_value;

use crate::messages::Ready;
use crate::start_list::FINISHED_ON_FIRST_BOARD;

/// Who answers a message. None when nobody does.
pub trait Asks {
    fn ask<R: Request>(&self, asked: R) -> Option<Answering<R::Answer>>;
}

/// An answer, or nothing when it failed.
type Reading = LocalBoxFuture<'static, Option<Ready>>;

/// The answer the message gets by itself.
fn ready<R: Request>(core: &impl Asks, asked: R) -> Reading {
    let params = serde_json::to_value(&asked);
    let answering = core.ask(asked);
    Box::pin(async move {
        let answer = answering?.await.ok()?;
        Some(Ready {
            name: R::NAME.to_owned(),
            params: params.ok()?,
            answer: to_raw_value(&answer).ok()?,
        })
    })
}

/// The questions of `start_list::FIRST_BOARD`, with the parameters the page's stores send.
pub fn questions(project_id: Option<String>, core: &impl Asks) -> Vec<Reading> {
    let archive = tasks::ListArchivedPreview {
        limit: FINISHED_ON_FIRST_BOARD.into(),
    };
    let of_project = automations::List {
        project_id: project_id.clone(),
    };
    vec![
        ready(core, config::Get { project_id: None }),
        ready(core, config::GetGlobal {}),
        ready(core, app::GetVersion {}),
        ready(core, projects::List {}),
        ready(core, projects::GetCurrent {}),
        ready(core, project_groups::List {}),
        ready(core, tasks::List { swimlane_id: None }),
        ready(core, archive),
        ready(core, swimlanes::List { project_id: None }),
        ready(core, of_project),
        ready(core, board_config::GetBoardProfiles { project_id }),
        ready(core, board_config::GetShortcuts {}),
    ]
}
