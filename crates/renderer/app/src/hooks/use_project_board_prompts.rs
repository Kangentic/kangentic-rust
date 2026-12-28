//! The prompts of a project's board.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::use_hook;
use kangentic_artifact_viewer::bridge::messages::board_config::{
    GetPrompts, OnChanged, OnLocalApplied, OnPromptsChanged,
};
use kangentic_shared_content::board::prompts::{BoardPrompt, resolve_board_prompts};
use kangentic_shared_types::BoardPromptFiles;
use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live};
use kangentic_ui_stores_board::{Subscription, start};

use crate::frame::{Frame, use_frame};

type Read = Option<(String, Rc<BoardPromptFiles>)>;

/// The prompts in the order they show, with their names in the language of the app. Empty until they are read.
#[must_use]
pub fn use_project_board_prompts(project_path: Option<&str>, active: bool) -> Vec<BoardPrompt> {
    use_project_board_prompt_files(project_path, active).map_or_else(Vec::new, |files| {
        resolve_board_prompts(&files, kangentic_i18n::language())
    })
}

struct Reads {
    frame: Frame,
    path: String,
    read: Live<Read>,
    /// Goes up with each question. Only the answer to the newest counts.
    revision: Cell<u32>,
}

impl Reads {
    fn read_prompts(self: &Rc<Self>) {
        let this = Rc::clone(self);
        self.revision.set(self.revision.get() + 1);
        let requested = self.revision.get();
        let answer = self.frame.ask(GetPrompts {
            project_path: self.path.clone(),
        });
        let work = async move {
            match answer.await {
                Ok(files) if requested == this.revision.get() => {
                    // The same files again draw nothing, because the state is equal.
                    this.read
                        .set(|read| read.0 = Some((this.path.clone(), Rc::new(files))));
                }
                Ok(_) => {}
                Err(error) => this
                    .frame
                    .host
                    .report_failure("board_prompts", "read", &error),
            }
        };
        drop(start(|rest| self.frame.host.spawn(rest), work));
    }
}

/// The prompts as the project's files have them. While `active` they follow every change of the files, and
/// otherwise they are read once.
#[must_use]
pub fn use_project_board_prompt_files(
    project_path: Option<&str>,
    active: bool,
) -> Option<Rc<BoardPromptFiles>> {
    let frame = use_frame();
    let read = use_hook(Live::<Read>::default);
    let path = project_path
        .filter(|path| !path.is_empty())
        .map(str::to_owned);
    let keeps = read.clone();
    use_effect_with((path.clone(), active), move |(path, active)| {
        let reads = Rc::new(Reads {
            path: path.clone()?,
            read: keeps,
            revision: Cell::new(0),
            frame,
        });
        let follows = RefCell::new(Vec::new());
        if *active {
            let (frame, again) = (&reads.frame, |reads: &Rc<Reads>| {
                let reads = Rc::clone(reads);
                move || reads.read_prompts()
            });
            let (of_prompts, of_board, of_local) =
                (Rc::clone(&reads), again(&reads), again(&reads));
            follows.replace(vec![
                frame.hear(move |push: OnPromptsChanged| {
                    if push.project_path == of_prompts.path {
                        of_prompts.read_prompts();
                    }
                }),
                frame.hear(move |_: OnChanged| of_board()),
                frame.hear(move |_: OnLocalApplied| of_local()),
            ]);
        }
        let has_read = reads
            .read
            .get()
            .0
            .as_ref()
            .is_some_and(|(known, _)| *known == reads.path);
        if *active || !has_read {
            reads.read_prompts();
        }
        Some(Subscription::new(move || {
            reads.revision.set(reads.revision.get() + 1);
            drop(follows.take());
        }))
    });
    let (known, files) = use_live(&read)?;
    (Some(known) == path).then_some(files)
}
