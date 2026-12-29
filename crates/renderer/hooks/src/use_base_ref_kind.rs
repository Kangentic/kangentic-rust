//! What a task's base names: a branch, a tag or a commit.

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::core::use_hook;
use dioxus::prelude::use_context;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared, ready};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{GitResolveRefResult, GitResolveRefResultOkKind};
use kangentic_ui_stores::Subscription;
use serde::Serialize;

use crate::reactive::{Effect, Live, use_live};
use crate::window::{Answer, HooksWindow, until_dropped};

/// What a base names, as the main process answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BaseRefKind {
    pub kind: GitResolveRefResultOkKind,
    pub sha: String,
}

/// What this module asks of the main process.
pub trait BaseRefWindow: HooksWindow {
    /// `git.resolveRef`, for the open project without an id. With `fetch_tag` the main process may fetch the base
    /// from origin as a tag. The call asks, not the first poll.
    fn resolve_ref(
        &self,
        reference: &str,
        project_id: Option<&str>,
        fetch_tag: bool,
    ) -> Answer<GitResolveRefResult>;
}

/// The answer, for everyone who asked while it was on its way.
pub type BaseRefAnswer = Shared<LocalBoxFuture<'static, Result<GitResolveRefResult, CaughtError>>>;

/// A base in a project.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct BaseRefKey {
    project_id: String,
    reference: String,
}

struct Inner {
    window: Rc<dyn BaseRefWindow>,
    answered: RefCell<HashMap<BaseRefKey, GitResolveRefResult>>,
    in_flight: RefCell<HashMap<(BaseRefKey, bool), BaseRefAnswer>>,
}

/// What each base names, asked once. The root makes one and gives it as a context. A clone is the same one.
#[derive(Clone)]
pub struct BaseRefs(Rc<Inner>);

impl BaseRefs {
    #[must_use]
    pub fn new(window: Rc<dyn BaseRefWindow>) -> Self {
        Self(Rc::new(Inner {
            window,
            answered: RefCell::default(),
            in_flight: RefCell::default(),
        }))
    }

    /// Without a project it is the open one, by its id: a tag of one project does not answer for the same name in
    /// the project that opens next.
    fn key_of(&self, reference: &str, project_id: Option<&str>) -> BaseRefKey {
        let project_id = project_id.map(str::to_owned);
        BaseRefKey {
            project_id: project_id
                .or_else(|| self.0.window.current_project_id())
                .unwrap_or_default(),
            reference: reference.to_owned(),
        }
    }

    /// Asks the main process what a base names. An answer that names something is kept. A miss is not, because
    /// the branch or tag may be there a moment later.
    ///
    /// `fetch_tag` is for a base the person typed in the picker. A request without it never joins one with it, or
    /// the picker would read a miss from an answer that looked only at this computer.
    pub fn resolve(
        &self,
        reference: &str,
        project_id: Option<&str>,
        fetch_tag: bool,
    ) -> BaseRefAnswer {
        let key = self.key_of(reference, project_id);
        if let Some(known) = self.0.answered.borrow().get(&key) {
            return ready(Ok(known.clone())).boxed_local().shared();
        }
        let request = (key, fetch_tag);
        if let Some(pending) = self.0.in_flight.borrow().get(&request) {
            return pending.clone();
        }
        let asked = self.0.window.resolve_ref(reference, project_id, fetch_tag);
        let (this, lands) = (self.clone(), request.clone());
        let answer = async move {
            let answer = asked.await;
            if let Ok(result @ GitResolveRefResult::Ok { .. }) = &answer {
                this.0
                    .answered
                    .borrow_mut()
                    .insert(lands.0.clone(), result.clone());
            }
            this.0.in_flight.borrow_mut().remove(&lands);
            answer
        };
        let answer = answer.boxed_local().shared();
        self.0
            .in_flight
            .borrow_mut()
            .insert(request, answer.clone());
        self.0.window.spawn(answer.clone().map(drop).boxed_local());
        answer
    }
}

/// What a row was drawn with.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    key: BaseRefKey,
    project_id: Option<String>,
}

/// One place that shows what a base names.
pub struct BaseRefRow {
    refs: BaseRefs,
    /// The last answer, with what it is the answer to.
    pub(crate) resolved: Live<Option<Resolved>>,
    drawn: RefCell<Option<Asked>>,
    asks: Effect<Option<Asked>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Resolved {
    key: BaseRefKey,
    result: GitResolveRefResult,
}

impl BaseRefRow {
    #[must_use]
    pub fn new(refs: BaseRefs) -> Self {
        Self {
            refs,
            resolved: Live::default(),
            drawn: RefCell::default(),
            asks: Effect::default(),
        }
    }

    /// Calls `run` when it has to be drawn again, until what comes back is dropped.
    pub fn on_change(&self, run: impl Fn() + 'static) -> Subscription {
        self.resolved.subscribe(move |_, _| run())
    }

    /// What to show, without asking anything.
    pub fn draw(
        &self,
        reference: &str,
        project_id: Option<&str>,
        enabled: bool,
    ) -> Option<BaseRefKind> {
        let reference = js::trim(reference);
        let asked = (enabled && !reference.is_empty()).then(|| Asked {
            key: self.refs.key_of(reference, project_id),
            project_id: project_id.map(str::to_owned),
        });
        self.drawn.replace(asked.clone());
        let key = asked?.key;
        let resolved = self.resolved.get();
        let result = match &resolved.0 {
            Some(resolved) if resolved.key == key => resolved.result.clone(),
            _ => self.refs.0.answered.borrow().get(&key)?.clone(),
        };
        match result {
            GitResolveRefResult::Ok { kind, sha, .. } => Some(BaseRefKind { kind, sha }),
            GitResolveRefResult::Failed { .. } => None,
        }
    }

    /// Asks about what was drawn.
    pub fn after_draw(&self) {
        let drawn = self.drawn.borrow().clone();
        self.asks.update(drawn, |asked| {
            let Asked { key, project_id } = asked.clone()?;
            let answer = self
                .refs
                .resolve(&key.reference, project_id.as_deref(), false);
            let ((is_over, asking), resolved) = (until_dropped(), self.resolved.clone());
            self.refs.0.window.spawn(Box::pin(async move {
                // A main process that does not answer leaves it unknown.
                if let Ok(result) = answer.await
                    && !is_over.get()
                {
                    resolved.set(|now| now.0 = Some(Resolved { key, result }));
                }
            }));
            Some(asking)
        });
    }
}

/// Whether `reference` names a branch, a tag or a commit: `useBaseRefKind`. `None` while it is not known, for an
/// empty base, and for one that names nothing. It looks only at this computer, in the open project without an id.
#[must_use]
pub fn use_base_ref_kind(
    reference: &str,
    project_id: Option<&str>,
    enabled: bool,
) -> Option<BaseRefKind> {
    let refs = use_context::<BaseRefs>();
    let row = use_hook(|| Rc::new(BaseRefRow::new(refs)));
    let _ = use_live(&row.resolved);
    let kind = row.draw(reference, project_id, enabled);
    use_effect_each_drawing(move || row.after_draw());
    kind
}

/// A commit as the seven characters git shows. Any other base stays as it is, also a branch or a tag whose name
/// looks like a commit.
#[must_use]
pub fn short_ref_label(reference: &str, kind: Option<GitResolveRefResultOkKind>) -> &str {
    let is_sha = (8..=64).contains(&reference.len())
        && reference.bytes().all(|byte| byte.is_ascii_hexdigit());
    if kind == Some(GitResolveRefResultOkKind::Commit) && is_sha {
        &reference[..7]
    } else {
        reference
    }
}
