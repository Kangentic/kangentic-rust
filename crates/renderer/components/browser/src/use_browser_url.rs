//! The address a task's pane opens on, and what is saved of where it goes.
//!
//! Every page the pane shows becomes the task's own address, so the pane opens there again. The project's address
//! changes only when the user says so.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::browser::{ClearTaskUrl, GetUrls, SetTaskUrl};
use kangentic_artifact_viewer::bridge::messages::config::{
    GetProjectOverrides, SetProjectOverrides,
};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_stores_board::Running;
use kangentic_ui_stores_board::screen::{EndOfLife, Life, use_effect_after_children};
use serde_json::{Map, Value};

use crate::app::BrowserApp;
use crate::browser_url_resolution::{ResolvedBrowserUrl, resolve_browser_url};

/// Whose pane it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneOwner {
    pub task_id: String,
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserUrlState {
    pub loading: bool,
    pub project_default: Option<String>,
    pub task_override: Option<String>,
}

impl Default for BrowserUrlState {
    fn default() -> Self {
        Self {
            loading: true,
            project_default: None,
            task_override: None,
        }
    }
}

impl BrowserUrlState {
    /// The address, and where it is from.
    #[must_use]
    pub fn resolved(&self) -> ResolvedBrowserUrl {
        resolve_browser_url(
            self.task_override.as_deref(),
            self.project_default.as_deref(),
        )
    }
}

struct Inner {
    app: BrowserApp,
    state: Live<BrowserUrlState>,
    owner: RefCell<PaneOwner>,
    /// Whether the addresses were ever read. Then a page may show, and going back to loading would close it.
    has_resolved: Cell<bool>,
    last_recorded: RefCell<Option<String>>,
}

/// `{ ...value }`: a text and a list give their places as names, and anything else that is no object gives nothing.
fn members_of(value: Value) -> Map<String, Value> {
    let numbered = |items: Vec<Value>| {
        let named = items.into_iter().enumerate();
        named
            .map(|(place, item)| (place.to_string(), item))
            .collect()
    };
    match value {
        Value::Object(members) => members,
        Value::Array(items) => numbered(items),
        Value::String(text) => {
            let characters = text.chars();
            numbered(
                characters
                    .map(|character| character.to_string().into())
                    .collect(),
            )
        }
        _ => Map::new(),
    }
}

/// The addresses of one pane. A clone is the same one.
#[derive(Clone)]
pub struct BrowserUrls(Rc<Inner>);

impl PartialEq for BrowserUrls {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl BrowserUrls {
    #[must_use]
    pub fn new(app: BrowserApp, owner: PaneOwner) -> Self {
        Self(Rc::new(Inner {
            app,
            state: Live::default(),
            owner: RefCell::new(owner),
            has_resolved: Cell::default(),
            last_recorded: RefCell::default(),
        }))
    }

    #[must_use]
    pub fn state(&self) -> &Live<BrowserUrlState> {
        &self.0.state
    }

    fn set(&self, change: impl FnOnce(&mut BrowserUrlState)) {
        self.0.state.set(|state| change(&mut state.0));
    }

    fn owner(&self) -> PaneOwner {
        self.0.owner.borrow().clone()
    }

    /// Reads the addresses. The answer counts until what comes back is dropped.
    pub fn load(&self, owner: &PaneOwner) -> EndOfLife {
        self.0.owner.replace(owner.clone());
        if !self.0.has_resolved.get() {
            self.set(|state| state.loading = true);
        }
        let (urls, life) = (self.clone(), Life::default());
        let end = life.clone().end_on_drop();
        let answer = self.0.app.ask(GetUrls {
            task_id: owner.task_id.clone(),
            project_id: owner.project_id.clone(),
        });
        drop(self.0.app.start(async move {
            // The main process reports its own failures. A page that shows stays, and a new pane is empty.
            let answer = answer.await.ok();
            if life.is_over() {
                return;
            }
            // One that finds nothing says nothing about a page that shows.
            let answer = answer.filter(|urls_found| {
                let is_empty =
                    urls_found.project_default.is_none() && urls_found.task_override.is_none();
                !(urls.0.has_resolved.get() && is_empty)
            });
            if answer.is_some() {
                urls.0.has_resolved.set(true);
            }
            urls.set(|state| {
                if let Some(found) = answer {
                    state.project_default = found.project_default;
                    state.task_override = found.task_override;
                }
                state.loading = false;
            });
        }));
        end
    }

    /// Makes it the address of every task of the project that has none of its own.
    pub fn save_for_project(&self, url: String) -> Running<Result<(), CaughtError>> {
        let urls = self.clone();
        self.0.app.start(async move {
            let app = &urls.0.app;
            let mut overrides = app.ask(GetProjectOverrides {}).await?.unwrap_or_default();
            let browser = overrides.0.entry("browser").or_insert(Value::Null);
            let mut spread = members_of(browser.take());
            spread.insert("defaultUrl".to_owned(), url.clone().into());
            *browser = spread.into();
            app.ask(SetProjectOverrides { overrides }).await?;
            urls.set(|state| state.project_default = Some(url));
            Ok(())
        })
    }

    pub fn save_for_task(&self, url: String) -> Running<Result<(), CaughtError>> {
        let PaneOwner {
            task_id,
            project_id,
        } = self.owner();
        let urls = self.clone();
        self.0.app.start(async move {
            let message = SetTaskUrl {
                task_id,
                url: url.clone(),
                project_id,
            };
            urls.0.app.ask(message).await?;
            urls.set(|state| state.task_override = Some(url));
            Ok(())
        })
    }

    pub fn clear_task_override(&self) -> Running<Result<(), CaughtError>> {
        let PaneOwner {
            task_id,
            project_id,
        } = self.owner();
        let urls = self.clone();
        self.0.app.start(async move {
            urls.0
                .app
                .ask(ClearTaskUrl {
                    task_id,
                    project_id,
                })
                .await?;
            urls.set(|state| state.task_override = None);
            Ok(())
        })
    }

    /// The pane went to this page.
    pub fn record_navigation(&self, url: &str) {
        if url.is_empty() || self.0.last_recorded.borrow().as_deref() == Some(url) {
            return;
        }
        self.0.last_recorded.replace(Some(url.to_owned()));
        // The main process reports its own failures. The page shows all the same.
        drop(self.save_for_task(url.to_owned()));
    }
}

/// `useBrowserUrl`. Another `refresh_token` reads the addresses again, and never closes a page that shows.
pub fn use_browser_url(
    app: &BrowserApp,
    owner: &PaneOwner,
    refresh_token: u64,
) -> (BrowserUrls, BrowserUrlState) {
    let urls = use_hook(|| BrowserUrls::new(app.clone(), owner.clone()));
    let state = use_live(urls.state());
    let loads = urls.clone();
    use_effect_after_children((owner.clone(), refresh_token), move |(owner, _)| {
        loads.load(owner)
    });
    (urls, state)
}
