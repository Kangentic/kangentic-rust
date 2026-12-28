//! The diff viewers that show, for the page the original's tests run in. Monaco keeps such a list itself
//! (`monaco.editor.getDiffEditors()`), and those tests read it. A build of the app does not have this module.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use dioxus::prelude::*;
use kangentic_diff_editor::page::DiffEditor;

static LIVE: GlobalSignal<LiveViewers> = Signal::global(LiveViewers::default);

/// What happened to a viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// It got other texts, and nothing was put back in its place yet: `onDidChangeModel`.
    Replaced,
    /// Its texts were compared, and the app has done what follows: `onDidUpdateDiff`.
    Compared,
}

type Hears = Rc<dyn Fn(u32, Told)>;

/// The viewers in the order they came. It keeps none of them alive.
#[derive(Clone, Default)]
pub struct LiveViewers(Rc<RefCell<Kept>>);

#[derive(Default)]
struct Kept {
    last: u32,
    viewers: Vec<(u32, Weak<DiffEditor>)>,
    listeners: Vec<Hears>,
}

/// Call it where the screens run. Every call gives the same list.
#[must_use]
pub fn live_viewers() -> LiveViewers {
    LIVE.peek().clone()
}

impl LiveViewers {
    #[must_use]
    pub fn ids(&self) -> Vec<u32> {
        let kept = self.0.borrow();
        let shown = kept
            .viewers
            .iter()
            .filter(|(_, viewer)| viewer.strong_count() > 0);
        shown.map(|(id, _)| *id).collect()
    }

    /// Let go of it at once: the viewer leaves the page when the last one that holds it does.
    #[must_use]
    pub fn viewer(&self, id: u32) -> Option<Rc<DiffEditor>> {
        let kept = self.0.borrow();
        let (_, viewer) = kept.viewers.iter().find(|(known, _)| *known == id)?;
        viewer.upgrade()
    }

    /// Hears of every viewer for as long as the page lives.
    pub fn listen(&self, hears: impl Fn(u32, Told) + 'static) {
        self.0.borrow_mut().listeners.push(Rc::new(hears));
    }

    pub(crate) fn add(&self, viewer: &Rc<DiffEditor>) {
        let mut kept = self.0.borrow_mut();
        kept.viewers.retain(|(_, viewer)| viewer.strong_count() > 0);
        kept.last += 1;
        let id = kept.last;
        kept.viewers.push((id, Rc::downgrade(viewer)));
    }

    pub(crate) fn tell(&self, viewer: &Rc<DiffEditor>, what: Told) {
        let (id, listeners) = {
            let kept = self.0.borrow();
            let own = |(_, known): &&(u32, Weak<DiffEditor>)| {
                std::ptr::eq(known.as_ptr(), Rc::as_ptr(viewer))
            };
            let Some((id, _)) = kept.viewers.iter().find(own) else {
                return;
            };
            (*id, kept.listeners.clone())
        };
        // A listener can read the list again.
        for hears in listeners {
            hears(id, what);
        }
    }
}
