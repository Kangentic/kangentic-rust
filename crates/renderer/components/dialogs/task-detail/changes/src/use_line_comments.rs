//! Picking lines of a diff and the field under them: `useLineComments.tsx`. The pick is kept here. What colors it is a
//! mark on the text it is in, or a class on the removed lines where both texts are shown in one. The field stands under
//! the last picked line and goes along when the text is scrolled.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_diff_editor::page::{DiffEditor, Side, Spot};
use kangentic_diff_editor::ranges::{Position, Range};
use kangentic_diff_editor::view::draw::overlays::{Decoration, Look};
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::DiffContent;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use web_sys::MouseEvent;

use crate::changes_pick_diff::{LinePick, PickLineChange, build_pick_diff, pick_label};
use crate::line_comment_field::{LineCommentField, use_life};
use crate::line_pick::{ActivePick, DeletedTint, LINE_HEIGHT, LinePickHandlers, LinePicker};

/// The picked lines, as the agent reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedLines {
    pub lines: String,
    pub diff: String,
}

/// Sends a comment on lines, and answers whether it went or is held: `LineCommentsHandler.onSend`.
pub type SendComment = Callback<(PickedLines, String), LocalBoxFuture<'static, bool>>;

/// The viewer that shows, or none while it is not there.
pub type EditorSlot = Rc<RefCell<Option<Rc<DiffEditor>>>>;

/// In a narrower pane the field is as wide as the pane. In a wider one it starts where the text does.
const DOCKED_PANE_WIDTH: f64 = 420.0;
const FIELD_INSET: f64 = 6.0;
const FIELD_MAX_WIDTH: f64 = 440.0;
/// Of a field with one row.
const FIELD_HEIGHT: f64 = 40.0;

/// What shows. A pick goes with it.
#[derive(Clone, PartialEq)]
struct Shown {
    /// Another one for another file or another version of it.
    identity: String,
    content: Shared<DiffContent>,
}

#[derive(Clone, PartialEq)]
struct Picked {
    pick: Shared<ActivePick>,
    shown: Shown,
}

impl Picked {
    /// The rows of removed lines are made anew when a text changes, so a pick among them goes. One by its numbers
    /// stays, with what was typed.
    fn still_stands(&self, shown: &Shown) -> bool {
        let is_same_text = || {
            let (before, now) = (&self.shown.content.text, &shown.content.text);
            self.shown.content == shown.content
                || (before.original == now.original && before.modified == now.modified)
        };
        self.shown.identity == shown.identity && (self.pick.zone.is_none() || is_same_text())
    }
}

struct Picks {
    picked: Signal<Option<Picked>>,
    /// The field waits while the pointer is down, so it covers no line that a drag reaches for.
    picking: Signal<bool>,
    focus_token: Signal<u32>,
    layout_tick: Signal<u32>,
    diff_tick: Signal<u32>,
    /// What was drawn last.
    now: RefCell<Drawn>,
}

#[derive(Clone)]
struct Drawn {
    shown: Shown,
    send: Option<SendComment>,
    pick: Option<Shared<ActivePick>>,
}

fn count_up(mut tick: Signal<u32>) {
    let next = tick.peek().wrapping_add(1);
    tick.set(next);
}

impl Picks {
    fn has_pick(&self) -> bool {
        self.now.borrow().pick.is_some()
    }
}

impl LinePickHandlers for Picks {
    fn is_enabled(&self) -> bool {
        self.now.borrow().send.is_some()
    }

    fn current(&self) -> Option<ActivePick> {
        self.now.borrow().pick.as_deref().cloned()
    }

    fn picked(&self, pick: ActivePick) {
        let (mut picking, mut picked) = (self.picking, self.picked);
        let shown = self.now.borrow().shown.clone();
        picking.set(true);
        picked.set(Some(Picked {
            pick: Shared::new(pick),
            shown,
        }));
    }

    fn pick_ended(&self) {
        let mut picking = self.picking;
        picking.set(false);
        count_up(self.focus_token);
    }
}

pub struct LineComments {
    pub events: CommentEvents,
    /// The field, while lines are picked.
    pub field: Option<Element>,
}

/// Hears for the picks what the viewer tells. Call it in the component, not from the browser.
#[derive(Clone)]
pub struct CommentEvents {
    picks: Rc<Picks>,
    picker: Rc<LinePicker>,
}

impl CommentEvents {
    /// There is a new viewer. A drag that the old one cut short never ends by itself.
    pub fn attached(&self) {
        let mut picking = self.picks.picking;
        picking.set(false);
    }

    pub fn pressed(&self, viewer: &Rc<DiffEditor>, side: Side, event: &MouseEvent, spot: Spot) {
        self.picker.press(viewer, side, event, spot);
    }

    /// A text was scrolled or has another size.
    pub fn moved(&self) {
        // Without a pick there is nothing to put elsewhere.
        if self.picks.has_pick() {
            count_up(self.picks.layout_tick);
        }
    }

    /// The texts were compared. Other texts have lost the mark.
    pub fn compared(&self) {
        if self.picks.has_pick() {
            count_up(self.picks.diff_tick);
        }
    }
}

/// Colors the picked lines until it is dropped.
enum Tint {
    Numbered(Weak<DiffEditor>, Side),
    Deleted { _rows: DeletedTint },
}

impl Tint {
    fn new(viewer: &Rc<DiffEditor>, pick: &ActivePick) -> Self {
        if let Some(zone) = &pick.zone {
            return Self::Deleted {
                _rows: DeletedTint::new(zone, pick.lines),
            };
        }
        let LinePick { side, start, end } = pick.lines;
        let look = Look {
            class: Some("line-pick-line".into()),
            number_class: Some("line-pick-number".into()),
            is_whole_line: true,
            ..Look::default()
        };
        viewer.mark(
            side,
            vec![Decoration {
                range: Range::new(Position::new(start, 1), Position::new(end, 1)),
                look: Rc::new(look),
            }],
        );
        Self::Numbered(Rc::downgrade(viewer), side)
    }
}

impl Drop for Tint {
    fn drop(&mut self) {
        if let Self::Numbered(viewer, side) = self
            && let Some(viewer) = viewer.upgrade()
        {
            viewer.mark(*side, Vec::new());
        }
    }
}

/// The room there is, and where the picked lines are in it, in pixels from its top left.
#[derive(Debug, Clone, Copy)]
struct Room {
    width: f64,
    height: f64,
    pick_top: f64,
    pick_bottom: f64,
    /// Where the text starts.
    content_left: f64,
}

/// Under the last picked line, or over the first one when there is no room under it, and never outside of the pane.
fn field_style(room: Room) -> String {
    let below = room.height - room.pick_bottom - FIELD_INSET;
    // Over the first line it grows upward, so one that wraps covers no picked line.
    let place = if below >= FIELD_HEIGHT {
        format!("top: {}px", room.pick_bottom + 2.0)
    } else {
        let highest = room.height - FIELD_HEIGHT - FIELD_INSET;
        format!(
            "bottom: {}px",
            highest.min(room.height - room.pick_top + 2.0)
        )
    };
    if room.width < DOCKED_PANE_WIDTH {
        return format!("{place}; left: {FIELD_INSET}px; right: {FIELD_INSET}px;");
    }
    let left = room
        .content_left
        .min(room.width - FIELD_MAX_WIDTH - FIELD_INSET)
        .max(FIELD_INSET);
    let width = FIELD_MAX_WIDTH.min(room.width - 2.0 * FIELD_INSET);
    format!("{place}; left: {left}px; width: {width}px;")
}

fn pixels(value: i64) -> f64 {
    // No place in a window is near the limit.
    i32::try_from(value).unwrap_or(0).into()
}

fn lines_down(lines: usize) -> f64 {
    u32::try_from(lines).map_or(0.0, f64::from) * LINE_HEIGHT
}

fn place_field(viewer: &DiffEditor, area: &ElementRef, pick: &ActivePick) -> Option<String> {
    let area = area.get()?.get_bounding_client_rect();
    let LinePick { side, start, end } = pick.lines;
    let shown_in = if pick.zone.is_some() {
        Side::Modified
    } else {
        side
    };
    let editor = viewer.element(shown_in).get_bounding_client_rect();
    let (pick_top, pick_bottom) = if let Some(zone) = &pick.zone {
        let top = zone.margin.get_bounding_client_rect().top() - area.top();
        (
            top + lines_down(start.saturating_sub(zone.first_line)),
            top + lines_down((end + 1).saturating_sub(zone.first_line)),
        )
    } else {
        let top = editor.top() - area.top();
        let first = viewer.line_place(side, start);
        let last = viewer.line_place(side, end);
        (
            top + pixels(first.top),
            top + pixels(last.top + last.height),
        )
    };
    Some(field_style(Room {
        width: area.width(),
        height: area.height(),
        pick_top,
        pick_bottom,
        content_left: editor.left() - area.left() + pixels(viewer.sizes(shown_in).margin),
    }))
}

/// Sends a comment on the current pick. `false` keeps what was typed.
fn send_comment(
    picks: &Rc<Picks>,
    editor: &EditorSlot,
    life: Life,
    comment: String,
) -> LocalBoxFuture<'static, bool> {
    let (send, pick) = {
        let now = picks.now.borrow();
        (now.send, now.pick.clone())
    };
    let viewer = editor.borrow().clone();
    let (Some(viewer), Some(pick), Some(send)) = (viewer, pick, send) else {
        return async { false }.boxed_local();
    };
    let changes = viewer.changes().unwrap_or_default();
    let changes: Vec<_> = changes.iter().map(PickLineChange::from).collect();
    let picked = PickedLines {
        lines: pick_label(pick.lines),
        diff: build_pick_diff(
            &viewer.text(Side::Original),
            &viewer.text(Side::Modified),
            &changes,
            pick.lines,
        ),
    };
    let sent = send.call((picked, comment));
    let mut state = picks.picked;
    async move {
        let went = sent.await;
        // Other lines may have been picked while it went.
        if went && !life.is_over() && state.peek().as_ref().is_some_and(|now| now.pick == pick) {
            state.set(None);
        }
        went
    }
    .boxed_local()
}

/// Lets lines be picked in the viewer of `editor`, when there is somebody to `send` a comment to. `area` is what the
/// field is placed in, and `identity` another one for another file or another version of it.
pub fn use_line_comments(
    send: Option<SendComment>,
    editor: &EditorSlot,
    area: &ElementRef,
    identity: String,
    content: Shared<DiffContent>,
) -> LineComments {
    let life = use_life();
    let shown = Shown { identity, content };
    let picked = use_signal(|| None::<Picked>);
    let picking = use_signal(|| false);
    let focus_token = use_signal(|| 0);
    let layout_tick = use_signal(|| 0);
    let diff_tick = use_signal(|| 0);
    let mut style = use_signal(|| None::<String>);
    let pick = picked
        .read()
        .as_ref()
        .filter(|picked| send.is_some() && picked.still_stands(&shown))
        .map(|picked| picked.pick.clone());
    let drawn = Drawn {
        shown,
        send,
        pick: pick.clone(),
    };
    let (picks, picker) = use_hook(|| {
        let picks = Rc::new(Picks {
            picked,
            picking,
            focus_token,
            layout_tick,
            diff_tick,
            now: RefCell::new(drawn.clone()),
        });
        let handlers: Rc<dyn LinePickHandlers> = Rc::<Picks>::clone(&picks);
        (picks, Rc::new(LinePicker::new(handlers)))
    });
    picks.now.replace(drawn);

    let slot = Rc::clone(editor);
    use_effect_on((pick.clone(), diff_tick()), move |(pick, _)| {
        let viewer = slot.borrow().clone();
        Some(Tint::new(&viewer?, pick.as_ref()?))
    });
    let (slot, area) = (Rc::clone(editor), area.clone());
    use_effect_on((pick.clone(), layout_tick()), move |(pick, _)| {
        let viewer = slot.borrow().clone();
        let placed = viewer
            .zip(pick.as_ref())
            .and_then(|(viewer, pick)| place_field(&viewer, &area, pick));
        if *style.peek() != placed {
            style.set(placed);
        }
    });

    let sending = {
        let (picks, slot) = (Rc::clone(&picks), Rc::clone(editor));
        use_callback(move |comment| send_comment(&picks, &slot, life.clone(), comment))
    };
    let close = use_callback(move |()| {
        let mut picked = picked;
        picked.set(None);
    });
    let is_shown = send.is_some() && pick.is_some() && !picking();
    let field = style().filter(|_| is_shown).map(|style| {
        rsx! {
            LineCommentField {
                style,
                onsend: sending,
                onclose: close,
                focus_token: focus_token(),
            }
        }
    });
    LineComments {
        events: CommentEvents { picks, picker },
        field,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(identity: &str, original: &str) -> Shown {
        let content = serde_json::json!({
            "text": { "original": original, "modified": "after\n", "language": "plaintext" },
            "image": null,
        });
        Shown {
            identity: identity.to_owned(),
            content: Shared::new(serde_json::from_value(content).unwrap()),
        }
    }

    #[test]
    fn a_pick_goes_with_its_file_and_stays_when_the_text_of_it_changes() {
        let lines = LinePick {
            side: Side::Modified,
            start: 1,
            end: 1,
        };
        let picked = Picked {
            pick: Shared::new(ActivePick {
                lines,
                anchor: 1,
                zone: None,
            }),
            shown: shown("src/a.rs", "before\n"),
        };
        assert!(picked.still_stands(&shown("src/a.rs", "before\n")));
        assert!(picked.still_stands(&shown("src/a.rs", "another\n")));
        assert!(!picked.still_stands(&shown("src/b.rs", "before\n")));
    }
}
