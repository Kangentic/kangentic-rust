//! What is asked again when a sign-in was saved, beside what the original does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::{Case, load};
use kangentic_ui_backlog::connect::after_sign_in_saved::{SignInHost, after_sign_in_saved};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::{RendererFailure, RendererFailures};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::fakes::{Background, Requests, failure};

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
}

fn reporting() -> (RendererFailures, Rc<RefCell<Vec<RendererFailure>>>) {
    let failures = RendererFailures::new(|| "Error\n    at here".to_owned());
    let reports: Rc<RefCell<Vec<RendererFailure>>> = Rc::default();
    let sent = Rc::clone(&reports);
    failures.set_sink(Some(Rc::new(move |report| sent.borrow_mut().push(report))));
    (failures, reports)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignIn {
    before: IndexMap<String, Option<String>>,
    after: IndexMap<String, Option<String>>,
    project_id: Option<String>,
    tasks: Vec<(String, Option<String>)>,
    failing: Vec<String>,
}

struct Links {
    case: SignIn,
    is_loaded: Rc<Cell<bool>>,
    asked: RefCell<Vec<(String, Option<String>)>>,
    requests: Requests<Result<(), CaughtError>>,
}

impl SignInHost for Links {
    fn missing_by_url(&self) -> IndexMap<String, Option<String>> {
        let SignIn { before, after, .. } = &self.case;
        (if self.is_loaded.get() { after } else { before }).clone()
    }
    fn load_sign_ins(&self) -> LocalBoxFuture<'static, ()> {
        let is_loaded = Rc::clone(&self.is_loaded);
        async move { is_loaded.set(true) }.boxed_local()
    }
    fn current_project_id(&self) -> Option<String> {
        assert!(self.is_loaded.get());
        self.case.project_id.clone()
    }
    fn pull_request_links(&self) -> Vec<(String, String)> {
        assert!(self.is_loaded.get());
        let tasks = self.case.tasks.iter();
        tasks
            .filter_map(|(id, url)| Some((id.clone(), url.clone()?)))
            .collect()
    }
    fn resolve_pr(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let asked = (task_id.to_owned(), project_id.map(str::to_owned));
        self.asked.borrow_mut().push(asked);
        self.requests.ask()
    }
}

#[test]
fn a_sign_in() {
    check("after-sign-in-saved", |case| {
        let host = Rc::new(Links {
            case: case.argument(0),
            is_loaded: Rc::default(),
            asked: RefCell::default(),
            requests: Requests::default(),
        });
        let (failures, reports) = reporting();
        let is_over = Rc::new(Cell::new(false));
        let background = Background::default();
        let (saved, over) = (Rc::clone(&host), Rc::clone(&is_over));
        background.spawn(
            async move {
                after_sign_in_saved(&*saved, &failures).await;
                over.set(true);
            }
            .boxed_local(),
        );
        background.run();
        let before = json!([host.asked.borrow().len(), is_over.get()]);
        for (index, (id, _)) in host.asked.borrow().iter().enumerate() {
            let fails = host.case.failing.contains(id);
            host.requests
                .answer(index, if fails { Err(failure("x")) } else { Ok(()) });
        }
        background.run();
        assert!(is_over.get());
        let tags: Vec<_> = reports
            .borrow()
            .iter()
            .map(|report| json!(report.tags))
            .collect();
        json!([before, *host.asked.borrow(), tags])
    });
}
