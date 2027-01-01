//! Dragging a panel edge.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_ui_hooks::input::panel_drag::{
    PanelCursor, PanelDrag, PanelDragPage, follow_panel_drag,
};
use kangentic_ui_hooks::tasks::task_split_ratio::{
    clamp_split_ratio, displayed_split_ratio, split_ratio_from_pointer,
};
use kangentic_ui_kit::drag::Point;
use kangentic_ui_stores::Subscription;
use serde_json::{Value, json};

use crate::check;
use crate::play::{FakeWindow, play};

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

// ---- A panel's edge ----

type Hears<Heard> = Rc<RefCell<Vec<(u32, Rc<dyn Fn(Heard)>)>>>;

#[derive(Default)]
struct PanelPage {
    window: Rc<FakeWindow>,
    next_id: Cell<u32>,
    moves: Hears<Point>,
    releases: Hears<()>,
}

impl PanelPage {
    fn hear<Heard: 'static>(&self, hears: &Hears<Heard>, run: Rc<dyn Fn(Heard)>) -> Subscription {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        hears.borrow_mut().push((id, run));
        let hears = Rc::clone(hears);
        Subscription::new(move || hears.borrow_mut().retain(|(known, _)| *known != id))
    }
}

fn tell<Heard: Copy>(hears: &Hears<Heard>, heard: Heard) {
    let runs: Vec<_> = hears
        .borrow()
        .iter()
        .map(|(_, run)| Rc::clone(run))
        .collect();
    runs.into_iter().for_each(|run| run(heard));
}

impl PanelDragPage for PanelPage {
    fn set_body_style(&self, name: &str, value: &str) {
        self.window.note(json!(["style", name, value]));
    }
    fn on_mouse_move(&self, run: Box<dyn Fn(Point)>) -> Subscription {
        self.hear(&self.moves, run.into())
    }
    fn on_mouse_up(&self, run: Box<dyn Fn()>) -> Subscription {
        self.hear(&self.releases, Rc::new(move |()| run()))
    }
}

#[test]
fn a_panel_follows_the_pointer() {
    check("panel-drag", |case| {
        let window = Rc::new(FakeWindow::default());
        let page = Rc::new(PanelPage {
            window: Rc::clone(&window),
            ..PanelPage::default()
        });
        let steps: Vec<Vec<Value>> = case.argument(0);
        play(&window, &steps, |name, values| match name {
            "press" => {
                // The press itself is the thin part, which only a browser has.
                window.note(json!(["prevented"]));
                let cursors = [PanelCursor::Column, PanelCursor::Row];
                let (moves, released) = (Rc::clone(&window), Rc::clone(&window));
                let drag = PanelDrag {
                    cursor: cursors.into_iter().find(|cursor| values[0] == cursor.css()),
                    on_move: Box::new(move |at| moves.note(json!(["moves", at.x, at.y]))),
                    on_release: Box::new(move || released.note(json!(["released"]))),
                };
                follow_panel_drag(&(Rc::clone(&page) as Rc<dyn PanelDragPage>), drag);
            }
            "move" => tell(
                &page.moves,
                Point::new(number(&values[0]), number(&values[1])),
            ),
            "up" => tell(&page.releases, ()),
            other => panic!("no step {other}"),
        })
    });
}

#[test]
fn a_split_stays_between_its_ends() {
    check("clamp-split-ratio", |case| {
        clamp_split_ratio(case.argument(0))
    });
    check("split-ratio-from-pointer", |case| {
        split_ratio_from_pointer(case.argument(0), case.argument(1), case.argument(2))
    });
    check("displayed-split-ratio", |case| {
        displayed_split_ratio(case.argument(0), case.argument(1), case.argument(2))
    });
}
