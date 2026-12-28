//! The question before a task window goes with edits that nobody saved.

use dioxus::prelude::*;
use kangentic_ui_window_manager::components::unsaved_edits::{
    Leaving, UnsavedEdits, UnsavedEditsQuestion,
};
use serde_json::{Value, json};

use crate::cases;
use crate::pieces::pieces;
use crate::scene::{Step, read};

/// The longest description that can be saved, in the original.
const LONGEST: usize = 27_500;

#[component]
fn Question(leaving: Leaving, can_save: bool) -> Element {
    let discard = use_callback(|()| {});
    rsx! {
        UnsavedEditsQuestion {
            leaving,
            can_save,
            onsave: |()| {},
            ondiscard: discard,
            oncancel: |()| {},
        }
    }
}

/// A window on its form. It saves as `useTaskActions` does for a task with no agent: a plain save closes the window,
/// and one that fails changes nothing.
struct Form {
    title: String,
    description: usize,
    edits: UnsavedEdits,
    /// The save that runs, and where the window goes after it.
    saving: Option<Leaving>,
    lines: Vec<Value>,
}

impl Form {
    fn can_save(&self) -> bool {
        self.description <= LONGEST
    }

    fn go(&mut self, leaving: Option<Leaving>, title: &str) {
        match leaving {
            Some(Leaving::Close) => self.lines.push(json!(["close"])),
            Some(Leaving::PopOut) => self.lines.push(json!(["pop out", title])),
            None => {}
        }
    }

    fn leave(&mut self, leaving: Leaving) {
        let has_unsaved_edits = self.title != "Task" || self.description > 0;
        let goes = self.edits.leave(leaving, has_unsaved_edits);
        self.go(goes, "Task");
    }

    fn save(&mut self, then: Option<Leaving>) {
        if then.is_some() {
            self.saving = then;
            self.lines.push(json!(["save", self.title]));
        }
    }

    fn discard(&mut self) {
        let goes = self.edits.discard();
        self.go(goes, "Task");
    }

    fn act(&mut self, name: &str, values: &[Value]) {
        match name {
            "title" => self.title = read(values, 0),
            "description" => self.description = read(values, 0),
            "close" | "escape" => self.leave(Leaving::Close),
            "pop out" => self.leave(Leaving::PopOut),
            "save the form" => self.save(Some(Leaving::Close)),
            "confirm" if self.can_save() => {
                let then = self.edits.save(self.saving.is_some());
                self.save(then);
            }
            "confirm" | "discard" => self.discard(),
            "keep" => self.edits.keep_editing(),
            "answer" => {
                let (saved, title) = (self.saving.take(), self.title.clone());
                self.go(saved, &title);
            }
            "fail" => self.saving = None,
            "look" => {
                let shown = self.edits.asks().map(|leaving| {
                    let props = QuestionProps {
                        leaving,
                        can_save: self.can_save(),
                    };
                    let mut page = VirtualDom::new_with_props(Question, props);
                    page.rebuild_in_place();
                    pieces(&dioxus_ssr::render(&page))
                });
                self.lines.push(json!(["look", shown]));
            }
            other => panic!("no step {other}"),
        }
    }
}

#[test]
fn leaving_with_unsaved_edits() {
    for case in cases("unsaved-edits") {
        let mut form = Form {
            title: "Task".to_owned(),
            description: 0,
            edits: UnsavedEdits::default(),
            saving: None,
            lines: Vec::new(),
        };
        let play = |step: &Step| {
            let (name, values) = step.split_first().expect("a step starts with its name");
            form.act(name.as_str().expect("a name"), values);
            std::mem::take(&mut form.lines)
        };
        let left: Vec<Vec<Value>> = case.argument::<Vec<Step>>(0).iter().map(play).collect();
        case.assert_returns(&left);
    }
}
