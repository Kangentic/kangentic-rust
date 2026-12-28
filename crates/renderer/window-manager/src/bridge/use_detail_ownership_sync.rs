//! Tells the main process which tasks a layer shows.
//!
//! It always tells all of them, read from the windows. So nothing can be left over in the main process that no
//! window has any more, which would keep a task from ever opening again.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::use_hook;
use kangentic_artifact_viewer::bridge::messages::task_detail_ownership::SyncOwned;
use kangentic_shared_types::{TaskDetailHost, TaskDetailOwnershipSyncOwnedEntry as OwnedDetail};
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores_board::Subscription;

use crate::app::WindowsApp;
use crate::store::types::{ManagedWindow, WindowContentKind};
use crate::store::window_store::WindowManager;

type NameDetail = Rc<dyn Fn(&str) -> Option<OwnedDetail>>;
type FollowOthers = Rc<dyn Fn(Rc<dyn Fn()>) -> Vec<Subscription>>;

/// One layer, as the main process knows it.
#[derive(Clone)]
pub struct DetailOwnership {
    pub manager: WindowManager,
    pub host: TaskDetailHost,
    /// The task an anchor of the layer names, or `None` to leave the window out.
    pub anchor_to_detail: NameDetail,
    /// Whether the tasks can be known now. While they cannot, nothing is told, because an empty list says that the
    /// layer shows none.
    pub ready: Rc<dyn Fn() -> bool>,
    /// Calls back after each change of something else that the tasks are read from.
    pub extra_triggers: FollowOthers,
}

impl DetailOwnership {
    /// For a layer whose windows alone say which tasks it shows.
    pub fn new(
        manager: WindowManager,
        host: TaskDetailHost,
        anchor_to_detail: impl Fn(&str) -> Option<OwnedDetail> + 'static,
    ) -> Self {
        Self {
            manager,
            host,
            anchor_to_detail: Rc::new(anchor_to_detail),
            ready: Rc::new(|| true),
            extra_triggers: Rc::new(|_| Vec::new()),
        }
    }
}

/// `deriveOwnedDetails`. A hidden window has no terminal, so another window may show its task.
pub fn derive_owned_details<'a>(
    windows: impl IntoIterator<Item = &'a ManagedWindow>,
    anchor_to_detail: impl Fn(&str) -> Option<OwnedDetail>,
) -> Vec<OwnedDetail> {
    let mut seen = HashSet::new();
    windows
        .into_iter()
        .filter(|window| window.kind == WindowContentKind::TaskDetail && !window.is_dormant())
        .filter_map(|window| anchor_to_detail(&window.anchor))
        .filter(|detail| seen.insert((detail.project_id.clone(), detail.task_id.clone())))
        .collect()
}

/// What [`use_detail_ownership_sync`] does, and what it told last.
#[derive(Default)]
pub struct DetailOwnershipSync {
    last_sent: RefCell<Option<Vec<(String, String)>>>,
}

impl DetailOwnershipSync {
    fn report(&self, app: &WindowsApp, ownership: &DetailOwnership) {
        if !(ownership.ready)() {
            return;
        }
        let state = ownership.manager.get();
        let windows = state.windows.values().map(|window| &**window);
        let entries = derive_owned_details(windows, &*ownership.anchor_to_detail);
        // The windows change with every step of a drag, and what they show does not.
        let mut told: Vec<_> = entries
            .iter()
            .map(|entry| (entry.project_id.clone(), entry.task_id.clone()))
            .collect();
        told.sort();
        if self.last_sent.borrow().as_ref() == Some(&told) {
            return;
        }
        self.last_sent.replace(Some(told));
        drop(app.ask(SyncOwned {
            host: ownership.host,
            entries,
        }));
    }

    /// Tells it now, and after each change until what comes back is dropped.
    pub fn follow(self: &Rc<Self>, app: &WindowsApp, ownership: DetailOwnership) -> Subscription {
        let (sync, app) = (Rc::clone(self), app.clone());
        let follow_others = Rc::clone(&ownership.extra_triggers);
        let store = ownership.manager.store().clone();
        let report: Rc<dyn Fn()> = Rc::new(move || sync.report(&app, &ownership));
        report();
        let mut follows = vec![store.subscribe({
            let report = Rc::clone(&report);
            move |_, _| report()
        })];
        follows.extend(follow_others(report));
        Subscription::new(move || drop(follows))
    }
}

/// Call it where the page is, not inside the layer: the windows of a layer outlive it. What `ownership` holds when
/// the component is first drawn counts for as long as it lives.
pub fn use_detail_ownership_sync(app: &WindowsApp, ownership: DetailOwnership) {
    let sync = use_hook(|| Rc::new(DetailOwnershipSync::default()));
    let app = app.clone();
    use_effect_with((), move |()| Some(sync.follow(&app, ownership)));
}

/// `useBoardDetailOwnership`: the tasks the board shows. Its anchors name no project, so a task that is not on the
/// open project's board is left out. That can be one of the project before.
#[must_use]
pub fn board_detail_ownership(app: &WindowsApp) -> DetailOwnership {
    let (named, ready, board) = (app.clone(), app.clone(), app.board.clone());
    DetailOwnership {
        ready: Rc::new(move || ready.current_project_id().is_some()),
        extra_triggers: Rc::new(move |changed| vec![board.subscribe(move |_, _| changed())]),
        ..DetailOwnership::new(
            app.layers.board.clone(),
            TaskDetailHost::Board,
            move |anchor| {
                let project_id = named.current_project_id()?;
                named.board_task(anchor)?;
                Some(OwnedDetail {
                    project_id,
                    task_id: anchor.to_owned(),
                })
            },
        )
    }
}
