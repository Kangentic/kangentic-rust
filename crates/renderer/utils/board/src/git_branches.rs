//! A project's branches for the branch pickers, asked for once by however many pickers open together.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, ready};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::GitBranchChoice;

use crate::page::{Clock, Spawn};

/// How long an answer is used again.
const BRANCHES_CACHE_TTL_MS: i64 = 15_000;

/// The branches, or the error the main process answered with.
pub type BranchesAnswer = Result<Vec<GitBranchChoice>, CaughtError>;

/// Where the branches come from.
pub trait BranchSource {
    /// The project that is open.
    fn current_project_id(&self) -> Option<String>;
    /// Asks the main process, for the open project without an id. The call asks, not the first poll.
    fn list_branches(&self, project_id: Option<&str>) -> LocalBoxFuture<'static, BranchesAnswer>;
}

#[derive(Clone)]
struct Request {
    number: u64,
    project_id: Option<String>,
    answer: Shared<LocalBoxFuture<'static, BranchesAnswer>>,
}

struct CachedResult {
    project_id: Option<String>,
    branches: Vec<GitBranchChoice>,
    fetched_at: i64,
}

#[derive(Default)]
struct Cache {
    in_flight: RefCell<Option<Request>>,
    result: RefCell<Option<CachedResult>>,
    last_number: Cell<u64>,
}

/// The branches of the project asked for last.
pub struct GitBranches {
    source: Rc<dyn BranchSource>,
    clock: Rc<dyn Clock>,
    spawn: Rc<dyn Spawn>,
    cache: Rc<Cache>,
}

impl GitBranches {
    #[must_use]
    pub fn new(source: Rc<dyn BranchSource>, clock: Rc<dyn Clock>, spawn: Rc<dyn Spawn>) -> Self {
        Self {
            source,
            clock,
            spawn,
            cache: Rc::default(),
        }
    }

    /// The branches of a project, or of the open one. An error is not kept, so the next call asks again.
    pub fn fetch(
        &self,
        project_id: Option<&str>,
    ) -> Shared<LocalBoxFuture<'static, BranchesAnswer>> {
        let current = self.source.current_project_id();
        let target = project_id.map(str::to_owned).or_else(|| current.clone());
        if let Some(cached) = self.cache.result.borrow().as_ref()
            && cached.project_id == target
            && self.clock.now() - cached.fetched_at < BRANCHES_CACHE_TTL_MS
        {
            return ready(Ok(cached.branches.clone())).boxed_local().shared();
        }
        if let Some(request) = self.cache.in_flight.borrow().as_ref()
            && request.project_id == target
        {
            return request.answer.clone();
        }
        let named = target.as_deref().filter(|_| target != current);
        let listing = self.source.list_branches(named);
        let number = self.cache.last_number.get() + 1;
        self.cache.last_number.set(number);
        let answer = land(
            listing,
            number,
            target.clone(),
            Rc::clone(&self.cache),
            Rc::clone(&self.clock),
        )
        .boxed_local()
        .shared();
        *self.cache.in_flight.borrow_mut() = Some(Request {
            number,
            project_id: target,
            answer: answer.clone(),
        });
        self.spawn.spawn(answer.clone().map(drop).boxed_local());
        answer
    }

    /// Forgets the answer, after something changed the branches.
    ///
    /// Kept from the original: a request that is still on its way fills the cache again when it lands, with
    /// the branches from before the change.
    pub fn invalidate(&self) {
        *self.cache.in_flight.borrow_mut() = None;
        *self.cache.result.borrow_mut() = None;
    }
}

/// Waits for one request, and keeps its answer.
async fn land(
    listing: LocalBoxFuture<'static, BranchesAnswer>,
    number: u64,
    project_id: Option<String>,
    cache: Rc<Cache>,
    clock: Rc<dyn Clock>,
) -> BranchesAnswer {
    let answer = listing.await;
    if let Ok(branches) = &answer {
        *cache.result.borrow_mut() = Some(CachedResult {
            project_id,
            branches: branches.clone(),
            fetched_at: clock.now(),
        });
    }
    let mut in_flight = cache.in_flight.borrow_mut();
    if in_flight
        .as_ref()
        .is_some_and(|request| request.number == number)
    {
        *in_flight = None;
    }
    drop(in_flight);
    answer
}
