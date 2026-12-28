//! The cases of `tests/unit/use-browser-sign-in.test.ts`, and an answer that comes while a lookup is tracked.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use dioxus::prelude::*;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{IssueTracker, TaskIssueLink};
use kangentic_ui_backlog::connect::use_browser_sign_in::{
    BrowserSignIn, BrowserSignInAnswer, BrowserSignInOutcome, BrowserSignInProvider,
};
use kangentic_ui_backlog::issue_links::pending_issue_lookups::{
    pending_issue_lookup, track_issue_lookup,
};
use kangentic_ui_backlog::messages::CancelJiraSignIn;
use kangentic_ui_common::outside::Outside;
use kangentic_ui_kit::link::{Core, FakeCore};
use kangentic_ui_stores_board::Running;

/// Something a test answers by hand.
struct Later<T>(Rc<RefCell<(Option<T>, Option<Waker>)>>);

impl<T> Clone for Later<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Later<T> {
    fn new() -> Self {
        Self(Rc::default())
    }

    fn answer(&self, value: T) {
        let waker = {
            let mut later = self.0.borrow_mut();
            later.0 = Some(value);
            later.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Future for Later<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let mut later = self.0.borrow_mut();
        later.1 = Some(context.waker().clone());
        later.0.take().map_or(Poll::Pending, Poll::Ready)
    }
}

type Reports = Rc<RefCell<Vec<(&'static str, &'static str, String)>>>;

#[derive(Default)]
struct Reported(Reports);

impl Outside for Reported {
    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
    ) {
        self.0
            .borrow_mut()
            .push((area, operation, error.message.clone()));
    }
}

type Answer = Result<BrowserSignInAnswer, CaughtError>;

struct Page {
    dom: VirtualDom,
    fake: FakeCore,
    reports: Reports,
    sign_in: BrowserSignIn,
}

impl Page {
    fn new() -> Self {
        let mut dom = VirtualDom::new(VNode::empty);
        dom.rebuild_in_place();
        let fake = FakeCore::default();
        fake.answer(|_: CancelJiraSignIn| Ok(()));
        let reports = Reports::default();
        let sign_in = BrowserSignIn::new(
            BrowserSignInProvider::Jira,
            Core::new(fake.clone()),
            Rc::new(Reported(Rc::clone(&reports))),
        );
        Self {
            dom,
            fake,
            reports,
            sign_in,
        }
    }

    fn act<T>(&self, act: impl FnOnce(&BrowserSignIn) -> T) -> T {
        self.dom.in_scope(ScopeId::ROOT, || act(&self.sign_in))
    }

    fn run(&self) -> (Later<Answer>, Running<BrowserSignInOutcome>) {
        let later = Later::new();
        let start = later.clone();
        (later, self.act(|sign_in| sign_in.run(start)))
    }

    fn settle(&mut self) {
        let mut context = Context::from_waker(Waker::noop());
        while std::pin::pin!(self.dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            self.dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }

    /// How it ended, once all that can go on has gone on.
    fn outcome(
        &mut self,
        mut running: Running<BrowserSignInOutcome>,
    ) -> Option<BrowserSignInOutcome> {
        self.settle();
        match Pin::new(&mut running).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(outcome) => Some(outcome),
            Poll::Pending => None,
        }
    }

    fn cancels(&self) -> usize {
        let asked = self.fake.asked();
        asked
            .iter()
            .filter(|(name, _)| *name == "boards:jira:cancelSignIn")
            .count()
    }
}

fn saved() -> BrowserSignInAnswer {
    BrowserSignInAnswer {
        ok: true,
        ..BrowserSignInAnswer::default()
    }
}

fn failed(error: &str) -> BrowserSignInAnswer {
    BrowserSignInAnswer {
        error: Some(error.to_owned()),
        ..BrowserSignInAnswer::default()
    }
}

fn cancelled() -> BrowserSignInAnswer {
    BrowserSignInAnswer {
        cancelled: true,
        ..BrowserSignInAnswer::default()
    }
}

#[test]
fn a_dialog_that_goes_away_cancels_a_sign_in_that_waits() {
    let page = Page::new();
    let _running = page.run();
    page.act(BrowserSignIn::end);
    assert_eq!(page.cancels(), 1);

    let page = Page::new();
    page.act(BrowserSignIn::end);
    assert_eq!(page.cancels(), 0);
}

#[test]
fn a_saved_sign_in_counts_while_the_dialog_is_there() {
    let mut page = Page::new();
    let (later, running) = page.run();
    page.act(BrowserSignIn::end);
    later.answer(Ok(saved()));
    assert_eq!(page.outcome(running), Some(BrowserSignInOutcome::Stale));

    let mut page = Page::new();
    let (later, running) = page.run();
    page.act(BrowserSignIn::cancel);
    assert_eq!(page.cancels(), 1);
    later.answer(Ok(saved()));
    assert_eq!(page.outcome(running), Some(BrowserSignInOutcome::Saved));
}

#[test]
fn an_answer_the_dialog_moved_past_is_stale() {
    for answer in [failed("x"), cancelled()] {
        let mut page = Page::new();
        let (later, running) = page.run();
        page.act(BrowserSignIn::cancel);
        later.answer(Ok(answer));
        assert_eq!(page.outcome(running), Some(BrowserSignInOutcome::Stale));
    }

    let mut page = Page::new();
    let (first, first_running) = page.run();
    let (second, second_running) = page.run();
    first.answer(Ok(failed("x")));
    second.answer(Ok(failed("y")));
    assert_eq!(
        page.outcome(first_running),
        Some(BrowserSignInOutcome::Stale)
    );
    let failure = BrowserSignInOutcome::Failed(Some("y".to_owned()));
    assert_eq!(page.outcome(second_running), Some(failure));
}

#[test]
fn an_answer_that_counts_says_how_it_ended() {
    let mut page = Page::new();
    let (later, running) = page.run();
    assert_eq!(page.outcome(running), None, "nobody has answered");
    later.answer(Ok(failed("x")));

    for (answer, outcome) in [
        (
            failed("x"),
            BrowserSignInOutcome::Failed(Some("x".to_owned())),
        ),
        (cancelled(), BrowserSignInOutcome::Cancelled),
    ] {
        let (later, running) = page.run();
        later.answer(Ok(answer));
        assert_eq!(page.outcome(running), Some(outcome));
    }
}

#[test]
fn a_sign_in_is_cancelled_once_and_only_while_it_waits() {
    let mut page = Page::new();
    let (later, running) = page.run();
    later.answer(Ok(saved()));
    assert_eq!(page.outcome(running), Some(BrowserSignInOutcome::Saved));
    page.act(BrowserSignIn::cancel);
    assert_eq!(page.cancels(), 0);

    let _running = page.run();
    page.act(BrowserSignIn::cancel);
    page.act(BrowserSignIn::cancel);
    assert_eq!(page.cancels(), 1);
}

#[test]
fn a_start_that_throws_fails_in_plain_words_and_is_reported() {
    let decorated = "Error invoking remote method 'boards:jira:signIn': Error: boom";
    let thrown = CaughtError {
        name: Some("Error".to_owned()),
        message: decorated.to_owned(),
        code: None,
        errno: None,
        syscall: None,
        stack: None,
    };
    let mut page = Page::new();
    let (later, running) = page.run();
    later.answer(Err(thrown.clone()));
    let failure = BrowserSignInOutcome::Failed(Some("boom".to_owned()));
    assert_eq!(page.outcome(running), Some(failure));
    let report = ("jira-connect", "sign-in", decorated.to_owned());
    assert_eq!(page.reports.take(), std::slice::from_ref(&report));

    // One the dialog moved past is reported all the same.
    let (later, running) = page.run();
    page.act(BrowserSignIn::cancel);
    later.answer(Err(thrown));
    assert_eq!(page.outcome(running), Some(BrowserSignInOutcome::Stale));
    assert_eq!(page.reports.take(), [report]);
}

#[test]
fn a_save_finds_the_newest_lookup_until_it_ends() {
    let link = |number: &str| TaskIssueLink {
        url: format!("https://github.com/acme/web/issues/{number}"),
        tracker: IssueTracker::Github.into(),
        issue_id: number.to_owned(),
        display_id: format!("#{number}"),
        repository: None,
        title: None,
    };
    let mut page = Page::new();
    let (first, second) = (Later::new(), Later::new());
    let is_pending = |page: &Page, task: &str| page.act(|_| pending_issue_lookup(task).is_some());
    page.act(|_| drop(track_issue_lookup("t", first.clone())));
    assert!(is_pending(&page, "t"));
    assert!(!is_pending(&page, "other"));
    page.act(|_| drop(track_issue_lookup("t", second.clone())));

    // The older one ends, and the newer one is still what a save waits for.
    first.answer(Some(link("1")));
    page.settle();
    let waiting = page.act(|_| pending_issue_lookup("t"));
    second.answer(Some(link("2")));
    page.settle();
    assert!(!is_pending(&page, "t"));
    let found = waiting.map(|lookup| {
        let mut lookup = std::pin::pin!(lookup);
        lookup
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
    });
    assert_eq!(found, Some(Poll::Ready(Some(link("2")))));
}
