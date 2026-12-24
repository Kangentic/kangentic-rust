//! The core process: the databases and the terminals. It goes on when the window closes, and ends when it is
//! asked to.

mod board;
mod start;
mod terminals;

use std::process::ExitCode;
use std::sync::Arc;

use kangentic_core_link::{Claim, LinkError, Role, Services, claim};
use kangentic_run_guard::RunGuard;
use tokio::sync::Notify;

pub use self::start::{CoreProgram, find_core, stop_core, write_failure};

use self::board::BoardThread;
use self::terminals::TaskTerminals;
use crate::error::AppError;
use crate::messages::{
    AskBuild, CreateTask, DeleteTask, MoveTask, OpenTerminalOf, StopCore, UnarchiveTask, UpdateTask,
};

/// Runs until somebody asks it to stop. `build` is what it says when a window asks which build it is.
pub fn run(guard: &RunGuard, build: String) -> Result<ExitCode, AppError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .map_err(AppError::io("the core cannot start its threads"))?;
    runtime.block_on(async {
        // Before anything is opened, because only the one that has the claim may write.
        let claim = match claim(guard, Role::Core) {
            Err(LinkError::AlreadyRunning { .. }) => return Ok(ExitCode::SUCCESS),
            claim => claim?,
        };
        let board = BoardThread::start(guard).map_err(AppError::io("the core cannot start its threads"))?;
        serve(claim, &board, build).await?;
        Ok(ExitCode::SUCCESS)
    })
}

async fn serve(claim: Claim, board: &BoardThread, build: String) -> Result<(), LinkError> {
    let terminals = Arc::new(TaskTerminals::new(claim.terminals()));
    let stop = Arc::new(Notify::new());
    let mut services = Services::new();
    services.share(Arc::clone(&board.state))?;
    let on = board.clone();
    services.answer(move |_, CreateTask { input, project_id }| on.create(input, project_id))?;
    let on = board.clone();
    services.answer(move |_, UpdateTask { input, project_id }| on.update(input, project_id))?;
    let on = board.clone();
    services.answer(move |_, MoveTask { input, project_id }| on.move_to(input, project_id))?;
    let on = board.clone();
    services.answer(move |_, UnarchiveTask { input, project_id }| on.unarchive(input, project_id))?;
    let (on, playing) = (board.clone(), Arc::clone(&terminals));
    services.answer(move |_, DeleteTask { id, project_id }| {
        let playing = Arc::clone(&playing);
        let deleted = on.delete(id.clone(), project_id);
        async move {
            deleted.await?;
            playing.close(&id);
            Ok(())
        }
    })?;
    let state = Arc::clone(&board.state);
    services.answer(move |_, OpenTerminalOf { task_id }| {
        let is_there = || state.read(|state| state.tasks.iter().any(|task| task.id == task_id));
        let opened = terminals.open(&task_id, is_there);
        async move { opened }
    })?;
    services.answer(move |_, AskBuild {}| {
        let build = build.clone();
        async move { Ok(build) }
    })?;
    let asked = Arc::clone(&stop);
    services.answer(move |_, StopCore {}| {
        asked.notify_one();
        async { Ok(()) }
    })?;
    let ended = async {
        stop.notified().await;
        // While the claim still holds. After it another core may open the same databases.
        board.finish().await;
    };
    claim.serve(services, ended).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{Board, BoardChange};
    use kangentic_core_link::{JoinFrom, TerminalEvent, Update, Window};
    use serde_json::json;

    use std::time::Duration;

    /// SQLite takes away the `-wal` file of a database when the last connection to it closes.
    fn open_databases(guard: &RunGuard) -> Vec<String> {
        let folders = [guard.data_dir().to_owned(), guard.data_dir().join("projects")];
        let files = folders
            .iter()
            .flat_map(|folder| std::fs::read_dir(folder).unwrap());
        let names = files.map(|file| file.unwrap().file_name().to_string_lossy().into_owned());
        names.filter(|name| name.ends_with("-wal")).collect()
    }

    /// The whole core inside this process, and a window's end of the link to it.
    #[tokio::test]
    async fn a_window_sees_what_it_asked_for_and_the_core_ends_when_asked() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let claim = claim(&guard, Role::Core).unwrap();
        let board = BoardThread::start(&guard).unwrap();
        let core = tokio::spawn(async move { serve(claim, &board, "this build".to_owned()).await });

        let window = Window::connect(&guard, Role::Core).await.unwrap();
        assert_eq!(window.request(&AskBuild {}).await.unwrap(), "this build");
        let mut follower = window.follow::<Board>().await.unwrap();
        let Update::Whole { state, .. } = follower.next().await.unwrap() else {
            panic!("the first update is the whole state");
        };
        let project = state.project.map(|project| project.id);
        let create = CreateTask::new("one", "", &state.columns[0].id, project).unwrap();
        let task = window.request(&create).await.unwrap();
        assert_eq!(open_databases(&guard).len(), 2);
        let Update::Change { change, .. } = follower.next().await.unwrap() else {
            panic!("a new task is a change");
        };
        assert_eq!(change, BoardChange::Saved(vec![task.clone()]));

        // Each message reaches the write it names.
        let done = &state.columns.last().unwrap().id;
        let input = serde_json::from_value(json!({ "id": task.id, "title": "uno" })).unwrap();
        let update = UpdateTask {
            input,
            project_id: None,
        };
        assert_eq!(window.request(&update).await.unwrap().title, "uno");
        let input = json!({ "taskId": task.id, "targetSwimlaneId": done, "targetPosition": 0 });
        let to_done = MoveTask {
            input: serde_json::from_value(input).unwrap(),
            project_id: None,
        };
        window.request(&to_done).await.unwrap();
        let input = json!({ "id": task.id, "targetSwimlaneId": state.columns[1].id });
        let out = UnarchiveTask {
            input: serde_json::from_value(input).unwrap(),
            project_id: None,
        };
        let back = window.request(&out).await.unwrap().unwrap();
        assert_eq!(
            (back.swimlane_id, back.archived_at),
            (state.columns[1].id.clone(), None)
        );

        let ask = OpenTerminalOf {
            task_id: task.id.clone(),
        };
        let terminal = window.request(&ask).await.unwrap();
        assert_eq!(window.request(&ask).await.unwrap(), terminal, "a task has one");
        let joined = window.join_terminal(terminal.terminal, JoinFrom::Oldest).await;
        let (mut view, _input) = joined.unwrap();
        assert!(matches!(
            view.next().await.unwrap(),
            TerminalEvent::Output { at: 0, .. }
        ));

        let delete = DeleteTask {
            id: task.id.clone(),
            project_id: None,
        };
        window.request(&delete).await.unwrap();
        let ended = async { while view.next().await.unwrap() != TerminalEvent::Ended {} };
        tokio::time::timeout(Duration::from_secs(5), ended).await.unwrap();
        assert!(window.request(&ask).await.is_err(), "the task is gone");

        // The core can be gone before its answer is here.
        let _ = window.request(&StopCore {}).await;
        let lost = tokio::time::timeout(Duration::from_secs(5), window.lost()).await;
        assert!(lost.is_ok());
        assert_eq!(
            open_databases(&guard),
            Vec::<String>::new(),
            "closed before it lets go"
        );
        tokio::time::timeout(Duration::from_secs(5), core)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}
