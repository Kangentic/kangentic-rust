//! What is in a folder the user picked for a project, asked once per folder and kept for 15 seconds.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, ready};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::ProjectPathProbe;
use kangentic_ui_utils_board::page::{Clock, Spawn};

const PROBE_CACHE_TTL_MS: i64 = 15_000;

/// The main process, which looks at the folder.
pub trait ProjectPaths {
    fn probe_path(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<ProjectPathProbe, CaughtError>>;
}

/// The answer, for everyone who asked while it was on its way.
pub type ProbeAnswer =
    Shared<LocalBoxFuture<'static, Result<Rc<ProjectPathProbe>, Rc<CaughtError>>>>;

struct CachedProbe {
    probe: Rc<ProjectPathProbe>,
    fetched_at_ms: i64,
}

pub struct ProjectProbes {
    paths: Rc<dyn ProjectPaths>,
    clock: Rc<dyn Clock>,
    spawn: Rc<dyn Spawn>,
    last_ask: Cell<u64>,
    in_flight: RefCell<HashMap<String, (u64, ProbeAnswer)>>,
    cached: RefCell<HashMap<String, CachedProbe>>,
}

impl ProjectProbes {
    /// The page has one of these. `spawn` ends an ask that nobody waits for any more, so its answer is kept and
    /// the next one asks again after a failure.
    #[must_use]
    pub fn new(
        paths: Rc<dyn ProjectPaths>,
        clock: Rc<dyn Clock>,
        spawn: Rc<dyn Spawn>,
    ) -> Rc<Self> {
        Rc::new(Self {
            paths,
            clock,
            spawn,
            last_ask: Cell::new(0),
            in_flight: RefCell::default(),
            cached: RefCell::default(),
        })
    }

    /// Asks about a folder, unless the answer is known or on its way. A failure is not kept.
    pub fn fetch(self: &Rc<Self>, project_path: &str) -> ProbeAnswer {
        let now = self.clock.now();
        if let Some(cached) = self.cached.borrow().get(project_path)
            && now - cached.fetched_at_ms < PROBE_CACHE_TTL_MS
        {
            return ready(Ok(Rc::clone(&cached.probe))).boxed_local().shared();
        }
        if let Some((_, answer)) = self.in_flight.borrow().get(project_path) {
            return answer.clone();
        }
        let ask = self.last_ask.get() + 1;
        self.last_ask.set(ask);
        let (probes, path) = (Rc::clone(self), project_path.to_owned());
        let asked = self.paths.probe_path(project_path);
        let answer = async move {
            let probe = asked.await.map(Rc::new).map_err(Rc::new);
            probes.settle(&path, ask, probe.as_ref().ok());
            probe
        };
        let answer = answer.boxed_local().shared();
        self.in_flight
            .borrow_mut()
            .insert(project_path.to_owned(), (ask, answer.clone()));
        self.spawn.spawn(answer.clone().map(drop).boxed_local());
        answer
    }

    // As in the original, an answer that was on its way when the cache was emptied is kept all the same.
    fn settle(&self, project_path: &str, ask: u64, probe: Option<&Rc<ProjectPathProbe>>) {
        if let Some(probe) = probe {
            let cached = CachedProbe {
                probe: Rc::clone(probe),
                fetched_at_ms: self.clock.now(),
            };
            self.cached
                .borrow_mut()
                .insert(project_path.to_owned(), cached);
        }
        let mut in_flight = self.in_flight.borrow_mut();
        if in_flight
            .get(project_path)
            .is_some_and(|(latest, _)| *latest == ask)
        {
            in_flight.remove(project_path);
        }
    }

    /// Forgets every answer, after the app changed a folder itself.
    pub fn invalidate(&self) {
        let forgotten = self.in_flight.take();
        self.cached.take();
        drop(forgotten);
    }
}
