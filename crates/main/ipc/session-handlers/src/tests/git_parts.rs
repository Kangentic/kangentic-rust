//! A list of branches that fails for a reason that is not git's own.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_git_core::process::git_detector::GitInfo;
use kangentic_git_worktrees::WorktreeError;
use kangentic_shared_types::{GitBranchChoice, GitResolveRefResult};
use serde_json::json;

use super::bench::Bench;
use super::typed;
use super::world::FakeApp;
use crate::app::{FixedTags, Reports};
use crate::system::git::{GitMessages, ProjectGit};

struct Stopped;

impl ProjectGit for Stopped {
    fn forget_found(&self) {
        unreachable!()
    }

    fn detect(&self) -> LocalBoxFuture<'static, GitInfo> {
        unreachable!()
    }

    fn is_project_repo(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(true))
    }

    fn is_repo(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        unreachable!()
    }

    fn is_on_host(&self, _: &str) -> bool {
        false
    }

    fn branches(
        &self,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<GitBranchChoice>, WorktreeError>> {
        Box::pin(ready(Err(AbortError.into())))
    }

    fn resolve_ref(&self, _: &str, _: &str) -> LocalBoxFuture<'static, GitResolveRefResult> {
        unreachable!()
    }

    fn resolve_ref_and_fetch_tag(
        &self,
        _: &str,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<GitResolveRefResult, WorktreeError>> {
        unreachable!()
    }
}

#[derive(Default)]
struct Told(RefCell<Vec<String>>);

impl Reports for Told {
    fn report(
        &self,
        _: &'static str,
        error: &(dyn Error + 'static),
        _: FixedTags<'_>,
        _: FixedTags<'_>,
    ) {
        self.0.borrow_mut().push(error.to_string());
    }
}

/// The list of branches of the original catches everything, reports it and shows none.
#[test]
fn a_branch_list_that_fails_outside_of_git_is_reported_and_shows_no_branch() {
    let bench = Bench::new();
    let world = typed(json!({ "projects": [{ "id": "project-1", "path": "/p" }] }));
    let fake = FakeApp::new(&bench, world);
    let reports = Rc::new(Told::default());
    let messages = GitMessages {
        repos: fake.repos(),
        git: Rc::new(Stopped),
        reports: reports.clone(),
    };

    let listed = messages.list_branches(Some("project-1")).now_or_never();

    let listed = listed.expect("nothing is waited for").unwrap();
    assert!(listed.is_empty());
    assert_eq!(*reports.0.borrow(), [AbortError.to_string()]);
}
