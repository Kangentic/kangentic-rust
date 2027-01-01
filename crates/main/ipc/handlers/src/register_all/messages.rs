//! Which message each handler answers: the `ipcMain.handle` and `ipcMain.on` of the originals.
//!
//! A message is the type a screen sends, so the compiler compares the parameters of both ends. Each function here is
//! one `registerXxxHandlers`. The language messages are not here, because `index.ts` registers those.

mod board_connections;
mod failures;
mod own;
mod sessions;
mod system;
mod tasks;

use std::future::ready;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_core_link::Request;
use kangentic_ipc_task_lifecycle::tasks::task_write_announce::SenderPage;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{from_value, to_value};

use crate::app::Failure;

pub use self::board_connections::{BoardConnections, board_connections};
pub use self::failures::{caught, link_failure, link_failure_of};
pub use self::own::{
    accounts, analytics, backlog, board, browser, command_terminals, task_details, task_settings,
};
pub use self::sessions::{
    SessionMessages, sessions, shell_panes, task_archive, task_branch, task_crud, workflow_starts,
    workflows,
};
pub use self::system::{
    agent_commands, agents, clipboard, dialogs, handoffs, notifications, project_git, settings,
    shell, transcription, transcripts, usage_stats, windows,
};
pub use self::tasks::{
    artifacts, design_guide, git_actions, git_diff, leftover_processes, mcp_server, monitor,
    paused_tasks, phone_settings, pop_outs, project_boards, projects, search, task_moves,
};

/// What a handler gives back. The work of a handler without an `await` is done before it exists.
pub type Answering<Answer> = LocalBoxFuture<'static, Result<Answer, Failure>>;

/// Where the handlers go. The app puts them on the thread that everything here runs on.
///
/// The original starts a handler as its message arrives, and runs it up to its first `await` before it takes the next
/// message. So whoever calls a handler polls its answer once before it calls another.
pub trait Answers {
    /// `handler` answers every `R`. It gets the page that asks.
    fn answer<R: Request>(
        &mut self,
        handler: impl Fn(SenderPage, R) -> Answering<R::Answer> + 'static,
    );
}

/// Who has the part of the app that answers: the part itself, or what holds it.
pub trait Has<Part: ?Sized>: Clone + 'static {
    fn part(&self) -> Rc<Part>;
}

impl<Part: ?Sized + 'static> Has<Part> for Rc<Part> {
    fn part(&self) -> Rc<Part> {
        Self::clone(self)
    }
}

/// A handler without an `await`.
fn now<R: Request, Part: ?Sized + 'static>(
    answers: &mut impl Answers,
    part: &impl Has<Part>,
    work: impl Fn(&Part, SenderPage, R) -> Result<R::Answer, Failure> + 'static,
) {
    let part = part.clone();
    answers.answer(move |page, asked| Box::pin(ready(work(&part.part(), page, asked))));
}

/// An `async` handler.
fn later<R: Request, Part: ?Sized + 'static, Work>(
    answers: &mut impl Answers,
    part: &impl Has<Part>,
    work: impl Fn(Rc<Part>, SenderPage, R) -> Work + 'static,
) where
    Work: Future<Output = Result<R::Answer, Failure>> + 'static,
{
    let part = part.clone();
    answers.answer(move |page, asked| Box::pin(work(part.part(), page, asked)));
}

/// The same data as the type of the other end. The handlers keep what the original would keep of data that is not as it
/// should be, and that has no place in the type a screen reads.
fn retyped<Type: DeserializeOwned>(value: impl Serialize) -> Result<Type, Failure> {
    Ok(from_value(to_value(value)?)?)
}
