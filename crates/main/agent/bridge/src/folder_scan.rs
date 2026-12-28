//! `sessionId.fromFilesystem`: a search for the agent's own file, which asks about its session while it looks.
//!
//! The session is on the thread of the sessions, and the searches read files on other threads and ask from there. So a
//! search runs on a thread of its own, and each question goes to the thread of the sessions and waits for its answer.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::{Either, LocalBoxFuture, select};
use kangentic_pty_lifecycle::lifecycle::session_id_manager::{FolderScan, FolderScanDone};
use kangentic_shared_types::StoredCliTarget;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

type Question = Box<dyn FnOnce(&FolderScan) + Send>;

/// Starts one search.
pub type ScanFolder = Rc<dyn Fn(FolderScan, FolderScanDone)>;

/// Asks the session of a search. Never ask on the thread of the sessions, which would wait for itself.
#[derive(Clone)]
pub struct Asks(mpsc::UnboundedSender<Question>);

impl Asks {
    /// `None` once the sessions are gone.
    pub fn ask<Answer: Send + 'static>(
        &self,
        question: impl FnOnce(&FolderScan) -> Answer + Send + 'static,
    ) -> Option<Answer> {
        let (answer, answered) = std::sync::mpsc::channel();
        let asked = self.0.send(Box::new(move |scan| {
            // Whoever asked may have stopped waiting.
            let _ = answer.send(question(scan));
        }));
        asked.ok()?;
        answered.recv().ok()
    }

    /// `options.shouldContinue`
    #[must_use]
    pub fn should_continue(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let asks = self.clone();
        Arc::new(move || asks.ask(FolderScan::should_continue).unwrap_or(false))
    }

    /// `options.claimedSessionIds`
    #[must_use]
    pub fn claimed_session_ids(&self) -> Arc<dyn Fn() -> HashSet<String> + Send + Sync> {
        let asks = self.clone();
        Arc::new(move || {
            asks.ask(FolderScan::claimed_session_ids)
                .unwrap_or_default()
        })
    }
}

/// What a search is asked with.
pub struct Search {
    pub spawned_at_ms: i64,
    pub cwd: String,
    pub cli_target: Option<StoredCliTarget>,
    pub asks: Asks,
}

/// Runs `search` for each scan. Has to be called, and its answer too, on a thread with a `LocalSet`.
pub fn scan_with(
    search: impl Fn(Search) -> LocalBoxFuture<'static, Option<String>> + Send + Sync + 'static,
) -> ScanFolder {
    let search = Arc::new(search);
    Rc::new(move |scan, done| {
        let (asks, mut asked) = mpsc::unbounded_channel::<Question>();
        let start = Search {
            spawned_at_ms: scan.spawned_at_ms as i64,
            cwd: scan.cwd.clone(),
            cli_target: scan.cli_target.clone(),
            asks: Asks(asks),
        };
        // Dropped with the task below, so that no search outlives the sessions.
        let (listening, sessions_gone) = oneshot::channel::<()>();
        let search = Arc::clone(&search);
        let searching = tokio::task::spawn_blocking(move || {
            Handle::current().block_on(async move {
                match select(search(start), sessions_gone).await {
                    Either::Left((found, _)) => found,
                    Either::Right(_) => None,
                }
            })
        });
        tokio::task::spawn_local(async move {
            // Ends when the search has dropped what it asks with.
            while let Some(question) = asked.recv().await {
                question(&scan);
            }
            let found = searching.await.map_err(Into::into);
            drop(listening);
            done(found);
        });
    })
}
