//! The field for a comment on picked lines, used the way a person does. `LineCommentField.tsx` says what it does.

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use futures_util::FutureExt;
use kangentic_ui_changes::app::use_changes_app_provider;
use kangentic_ui_changes::line_comment_field::LineCommentField;

use crate::drawn::{self, Page};
use crate::markup::app_over;
use crate::shared::Queue;

const INPUT: &str = "line-comment-input";

/// Who the comments go to.
#[derive(Default)]
struct Agent {
    heard: RefCell<Vec<String>>,
    /// Whether a comment went. Without one it is still on its way.
    answer: Cell<Option<bool>>,
    work: Rc<Queue>,
}

#[derive(Clone, Props)]
struct FieldProps {
    agent: Rc<Agent>,
}

impl PartialEq for FieldProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.agent, &other.agent)
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Field(FieldProps { agent }: FieldProps) -> Element {
    let work = Rc::clone(&agent.work);
    use_changes_app_provider(|| app_over(work));
    rsx! {
        LineCommentField {
            style: "",
            onsend: move |text: String| {
                agent.heard.borrow_mut().push(text);
                let agent = Rc::clone(&agent);
                poll_fn(move |_| agent.answer.get().map_or(Poll::Pending, Poll::Ready)).boxed_local()
            },
            onclose: |()| {},
            focus_token: 0,
        }
    }
}

struct Desk {
    dom: VirtualDom,
    agent: Rc<Agent>,
}

impl Desk {
    fn with(text: &str) -> Self {
        let agent = Rc::new(Agent::default());
        let props = FieldProps {
            agent: Rc::clone(&agent),
        };
        let mut dom = VirtualDom::new_with_props(Field, props);
        dom.rebuild_in_place();
        let mut desk = Self { dom, agent };
        drawn::type_text(&desk.dom, INPUT, text);
        desk.settle();
        desk
    }

    fn settle(&mut self) {
        let mut context = Context::from_waker(Waker::noop());
        self.dom.in_scope(ScopeId::ROOT, || self.agent.work.run());
        while pin!(self.dom.wait_for_work()).poll(&mut context).is_ready() {
            self.dom.render_immediate(&mut NoOpMutations);
        }
    }

    fn press_enter(&mut self, with_shift: bool) -> Vec<&'static str> {
        let did = drawn::press_key_held(&self.dom, INPUT, "Enter", with_shift);
        self.settle();
        did
    }

    fn answer(&mut self, went: bool) {
        self.agent.answer.set(Some(went));
        self.settle();
    }

    fn holds(&self, text: &str) -> bool {
        let lines = Page::of(&self.dom).lines;
        let mut fields = lines.iter().filter(|line| line.starts_with("<textarea"));
        fields.any(|line| line.contains(&format!("value={text}")))
    }
}

#[test]
fn enter_sends_a_comment_and_shift_enter_leaves_the_key_to_the_field() {
    let mut desk = Desk::with("Why this?");
    assert_eq!(desk.press_enter(true), Vec::<&str>::new());
    assert_eq!(*desk.agent.heard.borrow(), Vec::<String>::new());
    assert_eq!(desk.press_enter(false), ["prevented"]);
    // One that is on its way is not sent again.
    desk.press_enter(false);
    assert_eq!(*desk.agent.heard.borrow(), ["Why this?"]);
}

#[test]
fn a_comment_that_did_not_go_stays_in_its_field() {
    let mut desk = Desk::with("Why this?");
    desk.press_enter(false);
    desk.answer(false);
    assert!(desk.holds("Why this?"));
    desk.answer(true);
    desk.press_enter(false);
    assert_eq!(desk.agent.heard.borrow().len(), 2);
    assert!(!desk.holds("Why this?"));
}
