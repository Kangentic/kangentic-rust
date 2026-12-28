//! The checks of a task's open pull request.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::use_hook;
use dioxus::prelude::{Callback, use_callback};
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared as SharedAnswer};
use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::tasks::ListPrChecks;
use kangentic_shared_types::{
    Number, OrUnknown, PRCheckStatus, PRChecks, PRMergeReadiness, PRState, Task,
};
use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live};
use kangentic_ui_stores_board::{Subscription, start};

use crate::frame::{Frame, until_dropped, use_frame};

/// How long after an answer with a running check the next question comes.
const PENDING_POLL_MS: f64 = 30_000.0;
/// How long one answer serves everything that shows the same pull request.
const SHARED_READ_TTL_MS: i64 = 10_000;

/// `None` when the question failed.
type Answer = Option<Option<Rc<PRChecks>>>;

#[derive(Clone)]
struct CachedRead {
    id: u64,
    at: i64,
    answer: SharedAnswer<LocalBoxFuture<'static, Answer>>,
}

/// The questions of the last seconds, which everything that shows the same pull request shares.
#[derive(Default)]
pub struct PrChecksReads {
    by_key: RefCell<IndexMap<String, CachedRead>>,
    last_id: Cell<u64>,
}

/// What a question is about.
#[derive(Clone, PartialEq)]
struct Subject {
    task_id: String,
    project_id: Option<String>,
    answer_key: String,
    /// Another state of the pull request asks again.
    read_key: String,
}

fn read_checks(frame: &Frame, of: &Subject, force: bool) -> CachedRead {
    let (now, reads) = (frame.host.now(), &frame.memory.pr_checks);
    let is_fresh = |read: &CachedRead| now - read.at < SHARED_READ_TTL_MS;
    if !force
        && let Some(read) = reads
            .by_key
            .borrow()
            .get(&of.read_key)
            .filter(|read| is_fresh(read))
    {
        return read.clone();
    }
    reads.by_key.borrow_mut().retain(|_, read| is_fresh(read));
    let answer = frame.ask(ListPrChecks {
        task_id: of.task_id.clone(),
        project_id: of.project_id.clone(),
    });
    let answer = async move { Some(answer.await.ok()?.map(Rc::new)) };
    reads.last_id.set(reads.last_id.get() + 1);
    let read = CachedRead {
        id: reads.last_id.get(),
        at: now,
        answer: answer.boxed_local().shared(),
    };
    reads
        .by_key
        .borrow_mut()
        .insert(of.read_key.clone(), read.clone());
    read
}

/// Forgets a question that failed, so that the next one is asked.
fn forget(frame: &Frame, key: &str, id: u64) {
    let mut reads = frame.memory.pr_checks.by_key.borrow_mut();
    if reads.get(key).is_some_and(|read| read.id == id) {
        reads.shift_remove(key);
    }
}

/// Whether the task has a pull request whose checks can be read: an open one or a draft.
#[must_use]
pub fn task_has_checkable_pr(task: Option<&Task>) -> bool {
    task.is_some_and(|task| {
        let is_open = matches!(
            task.pr_state,
            Some(OrUnknown::Known(PRState::Open | PRState::Draft))
        );
        task.pr_url.as_ref().is_some_and(|url| !url.is_empty())
            && task.pr_number.is_some()
            && is_open
    })
}

/// How many things of a pull request an agent could fix: its failed checks, and a conflict.
#[must_use]
pub fn pr_fix_count(task: Option<&Task>, checks: Option<&PRChecks>) -> usize {
    let Some(task) = task.filter(|task| task_has_checkable_pr(Some(task))) else {
        return 0;
    };
    let conflicts =
        task.pr_merge_readiness == Some(OrUnknown::Known(PRMergeReadiness::Conflicting));
    let failed = checks.map_or(0, |checks| count_of(checks, PRCheckStatus::Failed));
    failed + usize::from(conflicts)
}

fn count_of(checks: &PRChecks, status: PRCheckStatus) -> usize {
    let status = OrUnknown::Known(status);
    checks
        .checks
        .iter()
        .filter(|check| check.status == status)
        .count()
}

#[derive(Clone, PartialEq)]
pub struct PrChecksState {
    pub checks: Option<Rc<PRChecks>>,
    /// Asks again now, whatever was answered a moment ago.
    pub refresh: Callback<()>,
}

/// The questions of one component.
struct Questions {
    frame: Frame,
    of: Subject,
    answer: Live<Option<(String, Option<Rc<PRChecks>>)>>,
    is_over: Rc<Cell<bool>>,
    next: RefCell<Option<Subscription>>,
}

impl Questions {
    fn run(self: &Rc<Self>, force: bool) {
        let this = Rc::clone(self);
        let read = read_checks(&self.frame, &self.of, force);
        let work = async move {
            let Some(checks) = read.answer.await else {
                forget(&this.frame, &this.of.read_key, read.id);
                return;
            };
            if this.is_over.get() {
                return;
            }
            let is_running = |checks: &Rc<PRChecks>| count_of(checks, PRCheckStatus::Pending) > 0;
            let asks_again = checks.as_ref().is_some_and(is_running);
            this.answer
                .set(|answer| answer.0 = Some((this.of.answer_key.clone(), checks)));
            if asks_again {
                let asks = Rc::downgrade(&this);
                let next = this.frame.later(PENDING_POLL_MS, move || {
                    if let Some(this) = asks.upgrade() {
                        this.run(false);
                    }
                });
                this.next.replace(Some(next));
            }
        };
        drop(start(|rest| self.frame.host.spawn(rest), work));
    }
}

/// The checks of a task's pull request, read now and again while one of them runs.
#[must_use]
pub fn use_pr_checks(task: Option<&Task>, project_id: Option<&str>) -> PrChecksState {
    let frame = use_frame();
    let answer = use_hook(Live::<Option<(String, Option<Rc<PRChecks>>)>>::default);
    let force_token = use_hook(Live::<u32>::default);
    let last_force_token = use_hook(|| Rc::new(Cell::new(0)));

    let subject = task.filter(|task| task_has_checkable_pr(Some(task)) && !task.id.is_empty());
    let subject = subject.map(|task| {
        let number = task
            .pr_number
            .map_or_else(String::new, |number: Number| number.to_string());
        let project = project_id.unwrap_or_default();
        let answer_key = format!("{project}\0{}\0{number}", task.id);
        let state = task.pr_state.as_ref().map_or("", OrUnknown::as_str);
        let readiness = task
            .pr_merge_readiness
            .as_ref()
            .map_or("", OrUnknown::as_str);
        Subject {
            task_id: task.id.clone(),
            project_id: project_id.map(str::to_owned),
            read_key: format!("{answer_key}\0{state}\0{readiness}"),
            answer_key,
        }
    });
    let token = use_live(&force_token);
    let keeps = answer.clone();
    use_effect_with((subject.clone(), token), move |(subject, token)| {
        let (is_over, ends) = until_dropped();
        let questions = Rc::new(Questions {
            frame,
            of: subject.clone()?,
            answer: keeps,
            is_over,
            next: RefCell::default(),
        });
        questions.run(last_force_token.replace(*token) != *token);
        Some(Subscription::new(move || {
            drop(ends);
            drop(questions.next.take());
        }))
    });
    let refresh = use_callback(move |()| {
        force_token.set(|token| token.0 += 1);
    });
    let current =
        use_live(&answer).filter(|(key, _)| subject.is_some_and(|of| of.answer_key == *key));
    PrChecksState {
        checks: current.and_then(|(_, checks)| checks),
        refresh,
    }
}
