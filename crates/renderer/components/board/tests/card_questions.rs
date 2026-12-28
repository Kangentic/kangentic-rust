//! What a card asks before its task goes, used the way a person does. `TaskCard.tsx` and `ConfirmDialog.tsx` say what it does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use dioxus_html::{SerializedFormData, SerializedMouseData};
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::load;
use kangentic_shared_types::Task;
use kangentic_ui_board::task_card::TaskCard;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_stores_board::Shared;
use serde_json::{Value, json};

use crate::drawn::{self, Page};
use crate::markup::app::main_process::MainProcess;
use crate::markup::app::{read, use_app_with};

#[derive(Clone, Props)]
struct CardProps {
    scenario: Value,
    main: Rc<MainProcess>,
}

impl PartialEq for CardProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.main, &other.main)
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Card(CardProps { scenario, main }: CardProps) -> Element {
    let time = LocalTime {
        now: 1_767_355_200_000.0,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    use_app_with(&scenario, Some(time), &main);
    let task: Shared<Task> = use_hook(|| read(&scenario["props"]["task"]));
    rsx! {
        TaskCard { task }
    }
}

struct Desk {
    dom: VirtualDom,
    main: Rc<MainProcess>,
}

impl Desk {
    /// The card of a task with a worktree. The main process writes down what it is asked, and never answers.
    fn open() -> Self {
        let cases = load(env!("CARGO_MANIFEST_DIR"), "draw-cards");
        let mut scenario: Value = cases.first().expect("a card").argument(0);
        scenario["props"]["task"]["worktree_path"] = json!("/work/app/.kangentic/worktrees/41");
        let main = Rc::new(MainProcess {
            asked: RefCell::default(),
            answers: RefCell::new(Some(HashMap::new())),
        });
        let props = CardProps {
            scenario,
            main: Rc::clone(&main),
        };
        let mut dom = VirtualDom::new_with_props(Card, props);
        dom.rebuild_in_place();
        let mut desk = Self { dom, main };
        desk.settle();
        desk
    }

    fn settle(&mut self) {
        let mut context = Context::from_waker(Waker::noop());
        while pin!(self.dom.wait_for_work()).poll(&mut context).is_ready() {
            self.dom.render_immediate(&mut NoOpMutations);
        }
    }

    fn click(&mut self, name: &str) {
        drawn::click(&self.dom, name, None);
        self.settle();
    }

    /// Picks a row of the card's menu.
    fn pick(&mut self, row: &str) {
        let mouse = SerializedMouseData::default();
        drawn::tell(&self.dom, "contextmenu", ("data-task-id", 0), mouse);
        self.settle();
        self.click(row);
    }

    fn tick(&mut self) {
        let ticked = SerializedFormData::new("true".to_owned(), Vec::new());
        drawn::tell(&self.dom, "change", ("<input", 0), ticked);
        self.settle();
    }

    fn shows(&self, test_id: &str) -> bool {
        let lines = Page::of(&self.dom).lines;
        let part = format!("data-testid={test_id}");
        lines
            .iter()
            .any(|line| line.split(" | ").any(|known| known == part))
    }

    /// The first word of what the main process was asked under this name.
    fn asked(&self, name: &str) -> Vec<Value> {
        let asked = self.main.asked.borrow();
        let asked = asked.iter().filter(|(known, _)| *known == name);
        asked.map(|(_, what)| what[0].clone()).collect()
    }
}

#[test]
fn delete_in_the_menu_of_a_card_asks_first() {
    let mut desk = Desk::open();
    desk.pick("context-delete-task");
    assert!(desk.shows("delete-task-dialog"));
    assert!(!desk.shows("task-context-menu"));
    desk.click("delete-task-dialog-cancel");
    assert!(!desk.shows("delete-task-dialog"));
    assert_eq!(desk.asked("tasks.delete"), Vec::<Value>::new());
    desk.pick("context-delete-task");
    desk.click("delete-task-dialog-confirm");
    assert_eq!(desk.asked("tasks.delete"), [json!("task-1")]);
}

#[test]
fn a_card_with_a_worktree_goes_to_the_backlog_only_after_a_yes() {
    let mut desk = Desk::open();
    desk.pick("context-send-to-backlog");
    assert!(desk.shows("send-to-backlog-dialog"));
    desk.click("send-to-backlog-dialog-cancel");
    assert!(!desk.shows("send-to-backlog-dialog"));
    assert_eq!(desk.asked("backlog.demote"), Vec::<Value>::new());
    desk.pick("context-send-to-backlog");
    desk.click("send-to-backlog-dialog-confirm");
    let asked = desk.asked("backlog.demote");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["taskId"], "task-1");
}

#[test]
fn a_box_that_was_ticked_counts_only_with_a_yes() {
    let mut desk = Desk::open();
    desk.pick("context-delete-task");
    desk.tick();
    desk.click("delete-task-dialog-cancel");
    // It asks again, and the box is empty again.
    desk.pick("context-delete-task");
    assert!(desk.shows("delete-task-dialog"));
    desk.click("delete-task-dialog-confirm");
    assert_eq!(desk.asked("config.set"), Vec::<Value>::new());

    let mut desk = Desk::open();
    desk.pick("context-delete-task");
    desk.tick();
    desk.click("delete-task-dialog-confirm");
    assert_eq!(
        desk.asked("config.set"),
        [json!({ "skipDeleteConfirm": true })]
    );
}
