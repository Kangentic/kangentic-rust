//! The warm answer sessions, one for each chat (`answer-session-pool.ts`).
//!
//! A session is started when the Knowledge Graph opens, so that the first question does not wait for the CLI,
//! and a chat keeps its session, so that the next one does not send the task table again. It ends with the chat,
//! with a failed answer, after ten minutes without a question, and when the app quits.

use std::collections::HashMap;
use std::io;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::prompt::answer_run_directory::{
    ANSWER_RUN_DIRECTORY_PREFIX, AnswerDirectories,
};
use kangentic_agent_common::agent::prompt::answer_session::AnswerSession;
use kangentic_agent_common::files::Files;
use kangentic_config::outside::{Later, caught_error};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use crate::answer::answer_tasks::AnswerTaskTable;
use crate::app::Caught;
use crate::store::connection::lock;

/// How long a session waits for a question.
pub const ANSWER_SESSION_IDLE: Duration = Duration::from_secs(10 * 60);

/// The folders the sessions run in.
pub trait RunDirectories: Send + Sync {
    /// # Errors
    /// When the disk refuses.
    fn make(&self) -> io::Result<String>;
    /// Removes the folder now. One that stays behind is left to the sweep.
    fn remove(&self, directory: &str);
    /// Removes those that earlier runs of the app left.
    fn sweep_stale(&self) -> Later<()>;
}

/// Folders of the system's folder for temporary files.
pub struct TempRunDirectories {
    pub files: Arc<dyn Files>,
    pub directories: Arc<AnswerDirectories>,
    pub platform: Platform,
    pub temp_directory: String,
}

impl RunDirectories for TempRunDirectories {
    fn make(&self) -> io::Result<String> {
        let prefix = self
            .platform
            .join(&[&self.temp_directory, ANSWER_RUN_DIRECTORY_PREFIX]);
        self.files.create_temp_directory(&prefix)
    }

    fn remove(&self, directory: &str) {
        // Windows can hold it for a moment after the CLI ended.
        let _ = self.files.remove_tree(directory);
    }

    fn sweep_stale(&self) -> Later<()> {
        let directories = Arc::clone(&self.directories);
        Box::pin(async move {
            directories.sweep_stale_answer_run_directories().await;
        })
    }
}

/// The session of a chat.
pub struct PooledAnswerSession<Primed> {
    pub chat_id: String,
    pub key: String,
    pub session: Arc<dyn AnswerSession>,
    /// What the first answer was made from. None until there is one.
    pub primed: Mutex<Option<Primed>>,
    directory: String,
    idle_timer: Mutex<IdleTimer>,
}

/// The wait for a question that runs. Its number tells it from one that was started over just as it ended.
#[derive(Default)]
struct IdleTimer {
    number: u64,
    task: Option<AbortHandle>,
}

/// What the first question of a chat was asked with. A question over the same scope uses the same table, so a
/// ticket still names the task it named before.
#[derive(Debug, Clone, PartialEq)]
pub struct PrimedAnswerChat {
    pub scope_signature: String,
    pub table: AnswerTaskTable,
}

struct State<Primed> {
    /// The one used last is at the end.
    sessions: Vec<Arc<PooledAnswerSession<Primed>>>,
    /// How many times each chat ended.
    ends: HashMap<String, u64>,
    has_swept: bool,
}

struct Pool<Primed> {
    directories: Arc<dyn RunDirectories>,
    runtime: Handle,
    idle: Duration,
    max_sessions: usize,
    state: Mutex<State<Primed>>,
}

/// `createAnswerSessionPool`
pub struct AnswerSessionPool<Primed>(Arc<Pool<Primed>>);

impl<Primed: Send + 'static> AnswerSessionPool<Primed> {
    /// Keeps one session: the Knowledge Graph shows once in the whole app, so nobody can reach a second one.
    #[must_use]
    pub fn new(directories: Arc<dyn RunDirectories>, runtime: Handle) -> Self {
        Self::with_limits(directories, runtime, ANSWER_SESSION_IDLE, NonZeroUsize::MIN)
    }

    #[must_use]
    pub fn with_limits(
        directories: Arc<dyn RunDirectories>,
        runtime: Handle,
        idle: Duration,
        max_sessions: NonZeroUsize,
    ) -> Self {
        Self(Arc::new(Pool {
            directories,
            runtime,
            idle,
            max_sessions: max_sessions.get(),
            state: Mutex::new(State {
                sessions: Vec::new(),
                ends: HashMap::new(),
                has_swept: false,
            }),
        }))
    }

    /// The chat's session when it has this key, lives and is free. Otherwise a new one takes its place, which
    /// `open` starts in a folder. None when the agent has no sessions.
    ///
    /// Whoever had to wait before this call passes the [`Self::end_generation`] from before the wait. A chat
    /// that ended since gets none.
    ///
    /// # Errors
    /// When there is no folder to be had, and with what `open` failed with.
    ///
    /// `open` runs while no other call of the pool can, so that a chat cannot end in between. It must not call
    /// the pool.
    pub fn take(
        &self,
        chat_id: &str,
        key: &str,
        end_generation: Option<u64>,
        open: impl FnOnce(&str) -> Result<Option<Arc<dyn AnswerSession>>, Caught>,
    ) -> Result<Option<Arc<PooledAnswerSession<Primed>>>, Caught> {
        let pool = &self.0;
        let mut state = lock(&pool.state);
        if end_generation.is_some_and(|generation| generation != ends_of(&state, chat_id)) {
            return Ok(None);
        }
        if let Some(index) = position(&state, chat_id) {
            let existing = Arc::clone(&state.sessions[index]);
            if existing.key == key && existing.session.is_alive() && !existing.session.is_busy() {
                state.sessions.remove(index);
                state.sessions.push(Arc::clone(&existing));
                pool.touch(&existing);
                return Ok(Some(existing));
            }
            pool.drop_at(&mut state, index);
        }
        while state.sessions.len() >= pool.max_sessions {
            pool.drop_at(&mut state, 0);
        }
        if !state.has_swept {
            state.has_swept = true;
            pool.runtime.spawn(pool.directories.sweep_stale());
        }
        let directory = pool
            .directories
            .make()
            .map_err(|error| Box::new(caught_error(&error)))?;
        let session = match open(&directory) {
            Ok(Some(session)) => session,
            other => {
                pool.directories.remove(&directory);
                return other.map(|_| None);
            }
        };
        let pooled = Arc::new(PooledAnswerSession {
            chat_id: chat_id.to_owned(),
            key: key.to_owned(),
            session,
            primed: Mutex::new(None),
            directory,
            idle_timer: Mutex::default(),
        });
        state.sessions.push(Arc::clone(&pooled));
        pool.touch(&pooled);
        Ok(Some(pooled))
    }

    /// Starts the wait for a question over, such as after a long answer.
    pub fn touch(&self, pooled: &Arc<PooledAnswerSession<Primed>>) {
        let state = lock(&self.0.state);
        if index_of(&state, pooled).is_some() {
            self.0.touch(pooled);
        }
    }

    /// Ends a session whose answer failed.
    pub fn discard(&self, pooled: &Arc<PooledAnswerSession<Primed>>) {
        let mut state = lock(&self.0.state);
        if let Some(index) = index_of(&state, pooled) {
            self.0.drop_at(&mut state, index);
        }
    }

    /// The chat ended, or the Knowledge Graph closed.
    pub fn end(&self, chat_id: &str) {
        let mut state = lock(&self.0.state);
        *state.ends.entry(chat_id.to_owned()).or_default() += 1;
        if let Some(index) = position(&state, chat_id) {
            self.0.drop_at(&mut state, index);
        }
    }

    /// How many times this chat ended.
    #[must_use]
    pub fn end_generation(&self, chat_id: &str) -> u64 {
        ends_of(&lock(&self.0.state), chat_id)
    }

    /// Ends every session, now, for when the app quits.
    pub fn dispose_all(&self) {
        let mut state = lock(&self.0.state);
        while !state.sessions.is_empty() {
            self.0.drop_at(&mut state, 0);
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        lock(&self.0.state).sessions.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn ends_of<Primed>(state: &State<Primed>, chat_id: &str) -> u64 {
    state.ends.get(chat_id).copied().unwrap_or_default()
}

fn position<Primed>(state: &State<Primed>, chat_id: &str) -> Option<usize> {
    state
        .sessions
        .iter()
        .position(|pooled| pooled.chat_id == chat_id)
}

/// Where this very session is. Another one of the same chat is not it.
fn index_of<Primed>(
    state: &State<Primed>,
    pooled: &Arc<PooledAnswerSession<Primed>>,
) -> Option<usize> {
    state
        .sessions
        .iter()
        .position(|known| Arc::ptr_eq(known, pooled))
}

impl<Primed: Send + 'static> Pool<Primed> {
    fn touch(self: &Arc<Self>, pooled: &Arc<PooledAnswerSession<Primed>>) {
        let (pool, waiting) = (Arc::downgrade(self), Arc::downgrade(pooled));
        let idle = self.idle;
        let mut idle_timer = lock(&pooled.idle_timer);
        idle_timer.number += 1;
        let number = idle_timer.number;
        let timer = self.runtime.spawn(async move {
            tokio::time::sleep(idle).await;
            if let (Some(pool), Some(pooled)) = (pool.upgrade(), waiting.upgrade()) {
                pool.end_idle(&pooled, number);
            }
        });
        if let Some(earlier) = idle_timer.task.replace(timer.abort_handle()) {
            earlier.abort();
        }
    }

    /// Ends a session that waited in vain. A question that came just now started the wait over, and then this
    /// one is too late.
    fn end_idle(&self, pooled: &Arc<PooledAnswerSession<Primed>>, number: u64) {
        let mut state = lock(&self.state);
        let is_current = lock(&pooled.idle_timer).number == number;
        if let Some(index) = index_of(&state, pooled).filter(|_| is_current) {
            self.drop_at(&mut state, index);
        }
    }

    fn drop_at(&self, state: &mut State<Primed>, index: usize) {
        let pooled = state.sessions.remove(index);
        if let Some(timer) = lock(&pooled.idle_timer).task.take() {
            timer.abort();
        }
        pooled.session.dispose();
        // Now for its files, one of which holds a live token. And again once the CLI is gone, because Windows
        // keeps the folder a program runs in.
        self.directories.remove(&pooled.directory);
        let directories = Arc::clone(&self.directories);
        let exited = pooled.session.exited();
        self.runtime.spawn(async move {
            exited.await;
            let remove = move || directories.remove(&pooled.directory);
            // It fails only when the program ends.
            let _ = tokio::task::spawn_blocking(remove).await;
        });
    }
}
