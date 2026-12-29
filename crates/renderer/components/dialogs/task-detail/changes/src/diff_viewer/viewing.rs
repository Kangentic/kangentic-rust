//! What `DiffViewer.tsx` does with the viewer after it was drawn: other texts, where it is scrolled to, folding, blame,
//! and going from change to change. The original keeps all of this in refs, and nothing here draws the component again
//! but [`Viewing::laid_out`].

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use dioxus::core::{Runtime, current_scope_id};
use dioxus::prelude::*;
use kangentic_diff_editor::page::{DiffEditor, Event, FindMemory, Hint, Note, Options, Side};
use kangentic_diff_editor::ranges::{LineRange, Position};
use kangentic_diff_editor::tokens::LanguageId;
use kangentic_shared_types::GitBlameLine;
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::messages::OpenExternal;
use kangentic_ui_common::page::{ElementRef, Frame, Listener, Timeout};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::DiffContent;
use kangentic_ui_utils_board::diff_scroll_memory::{
    DiffScrollAction, DiffScrollPosition, clamp_diff_scroll_top, resolve_diff_scroll_action,
};

use crate::app::ChangesApp;
use crate::changes_pick_diff::PickLineChange;
use crate::diff_viewer_snapshot::{
    DiffViewerSnapshot, DiffViewerSnapshotState, read_viewer, snapshot_diff_viewer,
};
#[cfg(feature = "spec-page")]
use crate::live_viewers::{Told, live_viewers};
use crate::use_line_comments::{CommentEvents, EditorSlot};

/// How the reader searches, and for what. The original has it in the storage of monaco, for all viewers.
pub(super) static FIND_MEMORY: GlobalSignal<FindMemory> = Signal::global(FindMemory::default);

/// A longer text gets its colors while it shows, not before.
const COLORED_FIRST_LINES: usize = 1000;
/// The longest a new file stays hidden while it is not in its place yet, in milliseconds.
const VEIL_MS: i32 = 200;
const VEIL: &str = "data-diff-veil";
/// Of the text of blame, in UTF-16 units.
const BLAME_LENGTH: usize = 32;

/// Which change to go to in a file that is opened by stepping past the end of another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeFocus {
    First,
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeDirection {
    Next,
    Previous,
}

/// The texts, and the file they belong to.
#[derive(Clone, PartialEq)]
pub(super) struct Texts {
    pub key: Option<String>,
    pub content: Shared<DiffContent>,
}

/// What the component was drawn with last.
#[derive(Clone)]
pub(super) struct Drawn {
    pub collapses_unchanged: bool,
    pub view_mode: String,
    pub memory_key: String,
    /// The texts are those of the file that is open, and are shown in the viewer.
    pub content_matches: bool,
    pub texts: Texts,
    pub blame: Option<Shared<Vec<GitBlameLine>>>,
    pub change_focus: Option<ChangeFocus>,
    pub on_change_focus_consumed: Option<Callback<()>>,
    pub on_cross_file: Option<Callback<ChangeDirection>>,
    pub comments: CommentEvents,
}

/// Goes back into the component, for what the browser and the viewer call.
#[derive(Clone)]
struct Place(Weak<Runtime>, ScopeId);

impl Place {
    fn here() -> Self {
        Self(Rc::downgrade(&Runtime::current()), current_scope_id())
    }

    fn enter(&self, run: impl FnOnce()) {
        if let Some(runtime) = self.0.upgrade() {
            runtime.in_scope(self.1, run);
        }
    }
}

struct TrackedScroll {
    key: String,
    position: DiffScrollPosition,
}

/// What still has to happen before the diff counts as laid out. It does not when this is dropped.
#[derive(Default)]
struct Settling {
    _timer: Option<Timeout>,
    _frame: Option<Frame>,
}

pub(super) struct Viewing {
    app: ChangesApp,
    faults: Faults,
    place: Place,
    slot: EditorSlot,
    /// Around the viewer. It has the veil.
    container: ElementRef,
    pub laid_out: Signal<bool>,
    drawn: RefCell<Drawn>,
    applied: RefCell<Option<Texts>>,
    /// The file that has to be put in its place yet.
    pending_reveal: RefCell<Option<String>>,
    /// Where it was put. It is put there once more when everything has its height.
    applied_reveal: RefCell<Option<(String, DiffScrollAction)>>,
    last_scroll: RefCell<Option<TrackedScroll>>,
    /// The lines that were hidden before a refresh.
    pending_folds: RefCell<Option<Vec<LineRange>>>,
    fold_timer: RefCell<Option<Timeout>>,
    folds_now: Cell<bool>,
    settling: RefCell<Option<Settling>>,
    veil_timer: RefCell<Option<Timeout>>,
    entered: RefCell<Option<String>>,
    /// The change that was gone to last.
    change_index: Cell<Option<usize>>,
    swaps_now: Cell<bool>,
    /// What the reader does to the viewer.
    acts: RefCell<Vec<Listener>>,
}

fn pixels(value: i64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a text is far lower than that")]
    let value = value as f64;
    value
}

fn whole(value: f64) -> i64 {
    #[expect(clippy::cast_possible_truncation, reason = "it came from whole pixels")]
    let value = value.round() as i64;
    value
}

fn first_units(text: &str, count: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(count).collect();
    String::from_utf16_lossy(&units)
}

fn scroll_of(editor: &DiffEditor) -> DiffScrollPosition {
    let (across, down) = editor.scroll_position(Side::Modified);
    DiffScrollPosition {
        scroll_top: pixels(down),
        scroll_left: pixels(across),
    }
}

impl Viewing {
    /// Call it while the component is drawn.
    pub(super) fn new(
        app: ChangesApp,
        slot: EditorSlot,
        container: ElementRef,
        laid_out: Signal<bool>,
        drawn: Drawn,
    ) -> Self {
        Self {
            app,
            faults: Faults::here(),
            place: Place::here(),
            slot,
            container,
            laid_out,
            pending_reveal: RefCell::new(Some(drawn.memory_key.clone())),
            drawn: RefCell::new(drawn),
            applied: RefCell::default(),
            applied_reveal: RefCell::default(),
            last_scroll: RefCell::default(),
            pending_folds: RefCell::default(),
            fold_timer: RefCell::default(),
            folds_now: Cell::new(false),
            settling: RefCell::default(),
            veil_timer: RefCell::default(),
            entered: RefCell::default(),
            change_index: Cell::new(None),
            swaps_now: Cell::new(false),
            acts: RefCell::default(),
        }
    }

    pub(super) fn draw(&self, drawn: Drawn) {
        let before = self.drawn.replace(drawn);
        drop(before);
    }

    /// Runs what a key asks for, which comes from outside the component.
    pub(super) fn enter(&self, run: impl FnOnce()) {
        self.place.enter(run);
    }

    pub(super) fn editor(&self) -> Option<Rc<DiffEditor>> {
        self.slot.borrow().clone()
    }

    fn memory_key(&self) -> String {
        self.drawn.borrow().memory_key.clone()
    }

    fn content_matches(&self) -> bool {
        self.drawn.borrow().content_matches
    }

    fn is_pending(&self, memory_key: &str) -> bool {
        self.pending_reveal.borrow().as_deref() == Some(memory_key)
    }

    fn show_laid_out(&self, is_so: bool) {
        let mut laid_out = self.laid_out;
        if *laid_out.peek() != is_so {
            laid_out.set(is_so);
        }
    }

    /// A timer that finds the viewer still there when it rings.
    fn after(
        self: &Rc<Self>,
        milliseconds: i32,
        run: impl FnOnce(&Rc<Self>) + 'static,
    ) -> Option<Timeout> {
        let viewing = Rc::downgrade(self);
        Timeout::new(milliseconds, move || {
            if let Some(viewing) = viewing.upgrade() {
                run(&viewing);
            }
        })
    }

    // The viewer comes and goes

    /// Puts the viewer in its element: `handleEditorMount`.
    pub(super) fn mount(self: &Rc<Self>, parent: &web_sys::Element, options: Options) {
        let texts = self.drawn.borrow().texts.clone();
        let (hears, place) = (Rc::downgrade(self), self.place.clone());
        let told = move |event| {
            place.enter(|| {
                if let Some(viewing) = hears.upgrade() {
                    viewing.hear(event);
                }
            });
        };
        let text = &texts.content.text;
        let mounted = DiffEditor::mount(
            parent,
            (&text.original, &text.modified),
            LanguageId::new(&text.language),
            options,
            &FIND_MEMORY.peek(),
            told,
        );
        let editor = match mounted {
            Ok(editor) => Rc::new(editor),
            Err(error) => {
                self.fail(&error);
                return;
            }
        };
        #[cfg(feature = "spec-page")]
        live_viewers().add(&editor);
        self.slot.replace(Some(editor));
        self.veil();
        self.applied.replace(Some(texts));
        // Once the reader takes over, nothing is put back in its place.
        let acts = ["wheel", "pointerdown", "keydown"].map(|name| {
            let viewing = Rc::downgrade(self);
            Listener::capture(parent, name, move |_| {
                if let Some(viewing) = viewing.upgrade() {
                    viewing.applied_reveal.take();
                }
            })
        });
        self.acts.replace(acts.into());
        self.swap();
        self.put_in_place();
        let comments = self.drawn.borrow().comments.clone();
        comments.attached();
    }

    pub(super) fn unmount(&self) {
        self.acts.take();
        // It can call back while it goes away, so nothing is borrowed then.
        let editor = self.slot.take();
        drop(editor);
    }

    /// The component goes away.
    pub(super) fn end(&self) {
        self.save_scroll(&self.memory_key());
        self.settling.take();
        self.fold_timer.take();
        self.veil_timer.take();
        self.unmount();
    }

    fn fail(&self, error: &kangentic_diff_editor::page::Error) {
        tracing::error!(%error, "the diff viewer failed");
        self.app.elsewhere.viewer_failed(error);
    }

    fn hear(self: &Rc<Self>, event: Event) {
        let comments = self.drawn.borrow().comments.clone();
        match event {
            Event::Compared => {
                if !self.swaps_now.get() {
                    self.put_in_place();
                }
                comments.compared();
                #[cfg(feature = "spec-page")]
                if let Some(editor) = self.editor() {
                    live_viewers().tell(&editor, Told::Compared);
                }
            }
            Event::Scrolled(side) => {
                if side == Side::Modified {
                    self.track_scroll();
                }
                comments.moved();
            }
            Event::Resized(_) => comments.moved(),
            Event::Pressed { side, event, spot } => {
                if let Some(editor) = self.editor() {
                    comments.pressed(&editor, side, &event, spot);
                }
            }
            Event::Colored(_) => {}
            // The original opens a window, which the app never lets happen: it hands the address to the browser.
            Event::Followed(url) => drop(self.app.ask(OpenExternal { url })),
            Event::Failed(error) => self.fail(&error),
            Event::Fault(fault) => self.faults.tell("diff_editor", fault.word()),
        }
    }

    /// What follows a comparison, and a viewer that is new.
    fn put_in_place(self: &Rc<Self>) {
        if !self.consume_change_focus() {
            self.consume_reveal(true);
        }
        self.apply_folds();
        self.apply_blame();
    }

    // The veil over a file that is not in its place yet

    fn set_veil(&self, state: &str) {
        if let Some(container) = self.container.get() {
            // It fails only for a name that is none.
            let _ = container.set_attribute(VEIL, state);
        }
    }

    fn veil(self: &Rc<Self>) {
        self.set_veil("on");
        let timer = self.after(VEIL_MS, |viewing| {
            viewing.veil_timer.take();
            viewing.set_veil("timed-out");
        });
        self.veil_timer.replace(timer);
    }

    fn unveil(&self) {
        self.veil_timer.take();
        let is_on =
            |container: web_sys::Element| container.get_attribute(VEIL).as_deref() == Some("on");
        if self.container.get().is_some_and(is_on) {
            self.set_veil("off");
        }
    }

    /// Gives the texts their colors and their heights, takes the veil off, and says so a frame later:
    /// `markDiffLaidOut`.
    ///
    /// The original waits up to two seconds for the colors of a language that is not loaded yet. Here all are there.
    fn settle(self: &Rc<Self>) {
        let Some(editor) = self.editor().filter(|editor| editor.changes().is_some()) else {
            return;
        };
        self.settling.take();
        for side in [Side::Original, Side::Modified] {
            if editor.line_count(side) <= COLORED_FIRST_LINES {
                editor.color_now(side);
            }
        }
        // Removed lines in between have the colors they were made with.
        editor.align_again();
        let timer = self.after(0, |viewing| {
            // One that was hidden meanwhile is not laid out.
            let Some(editor) = viewing.editor() else {
                return;
            };
            if let Some((key, action)) = viewing.applied_reveal.take() {
                viewing.apply_position(&editor, &key, action);
            }
            viewing.unveil();
            let settled = Rc::downgrade(viewing);
            let frame = Frame::new(move || {
                if let Some(viewing) = settled
                    .upgrade()
                    .filter(|viewing| viewing.editor().is_some())
                {
                    viewing.settling.take();
                    viewing.show_laid_out(true);
                }
            });
            viewing.settling.replace(Some(Settling {
                _frame: frame,
                ..Settling::default()
            }));
        });
        self.settling.replace(Some(Settling {
            _timer: timer,
            ..Settling::default()
        }));
    }

    // Blame

    pub(super) fn apply_blame(&self) {
        let Some(editor) = self.editor() else {
            return;
        };
        let blame = self.drawn.borrow().blame.clone();
        let last = editor.line_count(Side::Modified);
        let time = self.app.window.local_time();
        let note = |line: &GitBlameLine| {
            let number = usize::try_from(whole(line.line.get())).unwrap_or(0);
            let (hash, author) = (&line.short_hash, &line.author);
            (1..=last).contains(&number).then(|| Note {
                line: number,
                text: first_units(&format!("{hash}  {author}"), BLAME_LENGTH),
                class: "blame-gutter-annotation",
                hint: Some(Hint {
                    code: hash.clone(),
                    text: if line.date.is_empty() {
                        author.clone()
                    } else {
                        format!(
                            "{author} · {}",
                            time.format_relative_time(line.date.as_str())
                        )
                    },
                }),
            })
        };
        let notes = blame.iter().flat_map(|lines| lines.iter()).filter_map(note);
        editor.annotate(Side::Modified, notes.collect());
    }

    // Folding

    fn restore_folds(&self, editor: &DiffEditor) {
        if let Some(folds) = self.pending_folds.take() {
            editor.restore_folds(folds);
        }
    }

    /// Hides the unchanged lines or shows them: `applyCollapseFold`. To hide them it shows them first and hides them on
    /// the next timer, because the viewer takes a new comparison only then.
    pub(super) fn apply_folds(self: &Rc<Self>) {
        let Some(editor) = self.editor() else {
            return;
        };
        self.fold_timer.take();
        if !self.drawn.borrow().collapses_unchanged {
            self.pending_folds.take();
            editor.configure(|options| options.hides_unchanged = false);
            self.settle();
            return;
        }
        if editor.is_folded() {
            self.restore_folds(&editor);
            self.settle();
            return;
        }
        editor.configure(|options| options.hides_unchanged = false);
        let timer = self.after(0, |viewing| {
            viewing.fold_timer.take();
            let collapses = viewing.drawn.borrow().collapses_unchanged;
            if let Some(editor) = viewing.editor().filter(|_| collapses) {
                viewing.folds_now.set(true);
                editor.configure(|options| options.hides_unchanged = true);
                viewing.folds_now.set(false);
                viewing.restore_folds(&editor);
            }
            viewing.settle();
        });
        self.fold_timer.replace(timer);
    }

    // Going from change to change

    fn first_lines(&self) -> Option<Vec<usize>> {
        let changes = self.editor()?.changes()?;
        let first = |change| PickLineChange::from(change).modified_start_line_number;
        Some(changes.iter().map(first).collect())
    }

    fn show_change(&self, line: usize) {
        if let Some(editor) = self.editor() {
            self.applied_reveal.take();
            let line = line.max(1);
            editor.show_in_center(Side::Modified, line);
            let place = Position::new(line, 1);
            editor.select(Side::Modified, place, place);
        }
    }

    /// Goes to the next change or the one before, and past the last one to the next file.
    pub(super) fn navigate(&self, direction: ChangeDirection) {
        let lines = self.first_lines().unwrap_or_default();
        let next = match (direction, self.change_index.get()) {
            (ChangeDirection::Next, None) => Some(0),
            (ChangeDirection::Next, Some(index)) => {
                Some(index + 1).filter(|next| *next < lines.len())
            }
            (ChangeDirection::Previous, None) => lines.len().checked_sub(1),
            (ChangeDirection::Previous, Some(index)) => index.checked_sub(1),
        };
        if let Some(index) = next.filter(|_| !lines.is_empty()) {
            self.change_index.set(Some(index));
            // A refresh can leave fewer changes than were stepped through. In the original a step back then fails
            // on a change that is gone, and does nothing but count.
            if let Some(line) = lines.get(index) {
                self.show_change(*line);
            }
            return;
        }
        let cross = self.drawn.borrow().on_cross_file;
        if let Some(cross) = cross {
            cross.call(direction);
        }
    }

    /// Goes to the change that stepping into this file asked for. Says whether the file has its place by that, or
    /// will have it once the texts are compared.
    fn consume_change_focus(&self) -> bool {
        let (focus, consumed, matches) = {
            let drawn = self.drawn.borrow();
            (
                drawn.change_focus,
                drawn.on_change_focus_consumed,
                drawn.content_matches,
            )
        };
        let Some(focus) = focus.filter(|_| matches) else {
            return false;
        };
        let Some(lines) = self.first_lines() else {
            return self.editor().is_some();
        };
        let index = match focus {
            ChangeFocus::First => 0,
            ChangeFocus::Last => lines.len().saturating_sub(1),
        };
        let line = lines.get(index).copied();
        if let Some(line) = line {
            self.change_index.set(Some(index));
            self.show_change(line);
        }
        self.drawn.borrow_mut().change_focus = None;
        if let Some(consumed) = consumed {
            consumed.call(());
        }
        if line.is_some() {
            self.pending_reveal.take();
        }
        line.is_some()
    }

    // Where a file is scrolled to

    fn track_scroll(&self) {
        let key = self.memory_key();
        if self.swaps_now.get() || !self.content_matches() || self.is_pending(&key) {
            return;
        }
        if let Some(editor) = self.editor() {
            let position = scroll_of(&editor);
            self.last_scroll
                .replace(Some(TrackedScroll { key, position }));
        }
    }

    fn apply_position(&self, editor: &DiffEditor, key: &str, action: DiffScrollAction) {
        match action {
            DiffScrollAction::Restore { position } => {
                let reachable = clamp_diff_scroll_top(
                    position.scroll_top,
                    pixels(editor.scroll_height(Side::Modified)),
                    pixels(editor.sizes(Side::Modified).height),
                );
                editor.scroll_to(Side::Modified, None, Some(whole(reachable)));
                editor.scroll_to(Side::Modified, Some(whole(position.scroll_left)), None);
            }
            DiffScrollAction::RevealLineInCenter { line_number } => {
                editor.show_in_center(Side::Modified, usize::try_from(line_number).unwrap_or(1));
            }
            DiffScrollAction::ScrollToTop => editor.scroll_to(Side::Modified, Some(0), Some(0)),
        }
        self.last_scroll.replace(Some(TrackedScroll {
            key: key.to_owned(),
            position: scroll_of(editor),
        }));
    }

    /// Scrolls a file that was just opened to where it was left, or to its first change: `consumePendingReveal`.
    pub(super) fn consume_reveal(&self, can_show_first_change: bool) {
        let key = self.memory_key();
        let Some(editor) = self.editor() else {
            return;
        };
        if !self.is_pending(&key) || !self.content_matches() {
            return;
        }
        let saved = self.app.scrolls.saved(&key);
        if saved.is_none() && !can_show_first_change {
            return;
        }
        let lines = self.first_lines().filter(|_| saved.is_none());
        let lines = lines.map(|lines| {
            let lines = lines
                .into_iter()
                .map(|line| u32::try_from(line).unwrap_or(u32::MAX));
            lines.collect::<Vec<_>>()
        });
        let Some(action) = resolve_diff_scroll_action(saved, lines.as_deref()) else {
            return;
        };
        self.pending_reveal.take();
        self.apply_position(&editor, &key, action);
        self.applied_reveal.replace(Some((key, action)));
    }

    /// Another file is open, or the first one.
    pub(super) fn enter_file(&self, memory_key: &str) {
        let before = self.entered.replace(Some(memory_key.to_owned()));
        if let Some(before) = before {
            self.save_scroll(&before);
        }
        self.start_again(memory_key);
    }

    pub(super) fn start_again(&self, memory_key: &str) {
        self.pending_reveal.replace(Some(memory_key.to_owned()));
        self.change_index.set(None);
    }

    /// Keeps where a file was scrolled to, once it has had its place.
    fn save_scroll(&self, memory_key: &str) {
        let last = self.last_scroll.borrow();
        let last = last.as_ref().filter(|last| last.key == memory_key);
        if let Some(last) = last.filter(|_| !self.is_pending(memory_key)) {
            self.app.scrolls.save(memory_key, last.position);
        }
    }

    // Other texts

    /// Shows the texts the component was drawn with, when they are others: `swapDiffContent`. The same file keeps its
    /// place and its folds, as when an agent writes it while it is read.
    pub(super) fn swap(self: &Rc<Self>) {
        let (next, memory_key, matches) = {
            let drawn = self.drawn.borrow();
            (
                drawn.texts.clone(),
                drawn.memory_key.clone(),
                drawn.content_matches,
            )
        };
        let applied = self.applied.borrow().clone();
        let (Some(editor), Some(applied)) = (self.editor(), applied) else {
            return;
        };
        let is_other_file = applied.key != next.key;
        let is_same_text =
            applied.content == next.content || applied.content.text == next.content.text;
        if !is_other_file && is_same_text {
            return;
        }
        let mut kept = None;
        if is_other_file {
            if matches {
                self.pending_reveal.replace(Some(memory_key));
            }
            self.pending_folds.take();
            self.veil();
        } else if matches && !self.is_pending(&memory_key) {
            self.app.scrolls.save(&memory_key, scroll_of(&editor));
            self.pending_reveal.replace(Some(memory_key));
            kept = Some(editor.save_view());
        }
        self.swaps_now.set(true);
        self.settling.take();
        self.applied_reveal.take();
        self.show_laid_out(false);
        let text = &next.content.text;
        editor.replace(
            &text.original,
            &text.modified,
            LanguageId::new(&text.language),
        );
        #[cfg(feature = "spec-page")]
        live_viewers().tell(&editor, Told::Replaced);
        self.swaps_now.set(false);
        self.applied.replace(Some(next));
        if let Some(kept) = kept {
            let folds = kept.folds.clone();
            editor.restore_view(kept);
            self.pending_folds.replace(folds);
        }
    }

    /// For the report of a failure.
    pub(super) fn snapshot(&self) -> Option<DiffViewerSnapshot> {
        let editor = self.editor()?;
        let state = {
            let drawn = self.drawn.borrow();
            DiffViewerSnapshotState {
                view_mode: drawn.view_mode.clone(),
                language: drawn.texts.content.text.language.clone(),
                hide_unchanged_regions: drawn.collapses_unchanged,
                fold_reenable_pending: self.fold_timer.borrow().is_some(),
                fold_reenable_in_progress: self.folds_now.get(),
                content_matches: drawn.content_matches,
            }
        };
        Some(snapshot_diff_viewer(&read_viewer(&editor), &state))
    }
}
