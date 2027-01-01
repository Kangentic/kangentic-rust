//! `fixtures/record/detail-ownership.ts`

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_shared_types::{Number, TaskDetailHost};
use kangentic_task_detail::{DetailOwnerRegistry, OwnedDetail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::tasks::task_detail_ownership::{DetailPages, PageEvent, TaskDetails};
use crate::tests::bench::{Answer, Bench, Values, replay};

#[derive(Clone, Deserialize)]
struct Page {
    id: Number,
    #[serde(default)]
    minimized: bool,
    #[serde(default)]
    bare: bool,
}

#[derive(Deserialize)]
struct World {
    pages: Vec<Page>,
}

struct Pages {
    bench: Rc<Bench>,
    open: RefCell<Vec<Page>>,
}

impl Pages {
    fn find(&self, page: Number) -> Option<Page> {
        let open = self.open.borrow();
        open.iter().find(|open| open.id == page).cloned()
    }
}

impl DetailPages for Pages {
    fn open(&self) -> Vec<Number> {
        let open = self.open.borrow();
        let windows = open.iter().filter(|page| !page.bare);
        windows.map(|page| page.id).collect()
    }

    fn send(&self, page: Number, channel: &str, values: &[Value]) {
        if self.find(page).is_some() {
            let event = [json!("send"), json!(page), json!(channel)];
            self.bench
                .log(event.into_iter().chain(values.iter().cloned()).collect());
        }
    }

    fn has_window(&self, page: Number) -> bool {
        self.find(page).is_some_and(|page| !page.bare)
    }

    fn stays_in_background(&self) -> bool {
        false
    }

    fn is_minimized(&self, page: Number) -> bool {
        self.find(page).is_some_and(|page| page.minimized)
    }

    fn restore(&self, page: Number) {
        self.bench.log(json!(["restore", page]));
        let mut open = self.open.borrow_mut();
        let restored = open.iter_mut().filter(|open| open.id == page);
        restored.for_each(|page| page.minimized = false);
    }

    fn focus(&self, page: Number) {
        self.bench.log(json!(["focus", page]));
    }
}

struct App {
    pages: Rc<Pages>,
    details: TaskDetails,
}

fn app(bench: &Rc<Bench>, world: World) -> App {
    let pages = Rc::new(Pages {
        bench: bench.clone(),
        open: RefCell::new(world.pages),
    });
    let details = TaskDetails::new(pages.clone(), DetailOwnerRegistry::new());
    App { pages, details }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let details = &app.details;
    let project = |index| {
        values
            .get::<Option<String>>(index)
            .unwrap_or_else(|| "p".to_owned())
    };
    match method {
        "open" => {
            let (page, task, host) = (values.get(0), values.text(1), values.get(2));
            let destination = details.request_open(page, &project(3), &task, host);
            return Answer::Now(Ok(json!(destination)));
        }
        "owner" => return Answer::Now(Ok(json!(details.owner_of(&project(1), &values.text(0))))),
        "shows" => details.sync_owned(
            values.get(0),
            values.get(1),
            &values.get::<Vec<OwnedDetail>>(2),
        ),
        "navigates" => {
            let event = PageEvent::Navigates {
                is_main_frame: values.get(1),
                is_same_document: values.get(2),
            };
            details.page_event(values.get(0), event);
        }
        "crashes" => details.page_event(values.get(0), PageEvent::Crashed),
        "closes" => {
            let page: Number = values.get(0);
            app.pages.open.borrow_mut().retain(|open| open.id != page);
            details.page_event(page, PageEvent::Closed);
        }
        _ => panic!("{method} is no method"),
    }
    Answer::Nothing
}

#[test]
fn a_task_is_open_in_one_place() {
    replay("detail-owners", app, call);
}

/// The tools for developers list what is shown where, from the same list the app asks.
#[test]
fn the_list_of_shown_details_has_the_one_a_page_shows() {
    let bench = Bench::new();
    let world = serde_json::from_value(json!({ "pages": [{ "id": 1 }] })).unwrap();
    let app = app(&bench, world);
    assert!(app.details.snapshot().owners.is_empty());

    let page: Number = serde_json::from_value(json!(1)).unwrap();
    app.details
        .sync_owned(page, TaskDetailHost::Board, &[OwnedDetail::new("p", "t")]);

    assert_eq!(app.details.snapshot().owners.len(), 1);
}
