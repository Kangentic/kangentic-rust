//! The Timeline of an artifact: a slider over its versions.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::artifacts::local_artifacts::latest_version;
use kangentic_shared_content::artifacts::viewer_protocol::ViewerViewKey;
use kangentic_shared_types::{LocalArtifact, ViewerVersionRef};
use kangentic_ui_common::page::Timeout;
use kangentic_ui_hooks::reactive::use_memo_with;
use kangentic_ui_stores_board::screen::use_effect_on;

use super::timeline_model::{TimelineStop, timeline_stops};

/// How long the slider rests on a version before its page loads. Until then its picture shows.
const SETTLE_MS: i32 = 150;

#[derive(Debug, Clone, PartialEq)]
struct Session {
    started_on: ViewerVersionRef,
    step: ViewerVersionRef,
    prompt_open: bool,
}

/// The Timeline as it is drawn.
///
/// While it is open the version on the canvas is always pinned, so one that arrives goes to the end and moves
/// nothing.
#[derive(Clone, PartialEq)]
pub struct ArtifactTimelineState {
    pub open: bool,
    pub stops: Rc<Vec<TimelineStop>>,
    /// The stop the slider is on. While it moves, it is ahead of the version on the canvas.
    pub index: usize,
    pub prompt_open: bool,
    step: Option<ViewerVersionRef>,
    shown: Option<ViewerVersionRef>,
    newest: Option<ViewerVersionRef>,
    session: Signal<Option<Session>>,
    set_picked: Callback<Option<ViewerVersionRef>>,
}

fn place_of(stops: &[TimelineStop], version: Option<&ViewerVersionRef>) -> Option<usize> {
    stops.iter().position(|stop| Some(&stop.version) == version)
}

impl ArtifactTimelineState {
    /// The newest version is followed and not pinned, so the next save shows itself.
    fn close_on(&self, version: Option<ViewerVersionRef>) {
        let picked = version.filter(|version| Some(version) != self.newest.as_ref());
        self.set_picked.call(picked);
        let mut session = self.session;
        session.set(None);
    }

    fn change(&self, change: impl FnOnce(&mut Session)) {
        let mut session = self.session;
        let before = session.peek().clone();
        let mut after = before.clone();
        if let Some(after) = &mut after {
            change(after);
        }
        if after != before {
            session.set(after);
        }
    }

    pub fn set_prompt_open(&self, open: bool) {
        self.change(|session| session.prompt_open = open);
    }

    pub fn toggle(&self) {
        if self.open {
            self.keep();
        } else if let Some(shown) = &self.shown {
            self.set_picked.call(Some(shown.clone()));
            let mut session = self.session;
            session.set(Some(Session {
                started_on: shown.clone(),
                step: shown.clone(),
                prompt_open: false,
            }));
        }
    }

    pub fn step_to(&self, index: usize) {
        let stop = self.stops.get(index).or(self.stops.last());
        if let Some(stop) = stop {
            self.change(|session| session.step = stop.version.clone());
        }
    }

    /// Counts from the newest step and not from the drawn one, because two keys can come before a drawing.
    fn step_by(&self, count: isize) {
        self.change(|session| {
            let from = place_of(&self.stops, Some(&session.step)).unwrap_or(self.index);
            let last = self.stops.len().saturating_sub(1);
            let place = from.saturating_add_signed(count).min(last);
            if let Some(stop) = self.stops.get(place) {
                session.step = stop.version.clone();
            }
        });
    }

    /// Closes it on the version the slider is on.
    pub fn keep(&self) {
        self.close_on(self.step.clone());
    }

    pub fn on_key(&self, key: ViewerViewKey) {
        // As it was drawn: `session` in the original is the one of the last drawing.
        if !self.open {
            return;
        }
        match key {
            ViewerViewKey::Left => self.step_by(-1),
            ViewerViewKey::Right => self.step_by(1),
            ViewerViewKey::Enter => self.keep(),
            ViewerViewKey::Escape if self.prompt_open => self.set_prompt_open(false),
            ViewerViewKey::Escape => {
                let started_on = self
                    .session
                    .peek()
                    .as_ref()
                    .map(|open| open.started_on.clone());
                self.close_on(started_on);
            }
        }
    }
}

/// `set_picked` chooses the version on the canvas.
#[must_use]
pub fn use_artifact_timeline(
    artifact: &LocalArtifact,
    shown: Option<&ViewerVersionRef>,
    set_picked: Callback<Option<ViewerVersionRef>>,
) -> ArtifactTimelineState {
    let session = use_signal(|| None::<Session>);
    let stops = use_memo_with(artifact.clone(), |artifact| {
        Rc::new(timeline_stops(artifact))
    });
    let current = session.read().clone();
    let open = current.is_some() && !artifact.versions.is_empty();
    // A version that is deleted while the slider is on it leaves the one on the canvas.
    let stepped = current
        .as_ref()
        .and_then(|session| place_of(&stops, Some(&session.step)));
    let index = stepped.or_else(|| place_of(&stops, shown)).unwrap_or(0);
    let step = stops
        .get(index)
        .filter(|_| open)
        .map(|stop| stop.version.clone());
    use_effect_on((step.clone(), shown.cloned()), move |(step, shown)| {
        let step = step.clone().filter(|step| Some(step) != shown.as_ref())?;
        Timeout::new(SETTLE_MS, move || set_picked.call(Some(step)))
    });
    ArtifactTimelineState {
        open,
        index,
        prompt_open: current.is_some_and(|session| session.prompt_open),
        step,
        shown: shown.cloned(),
        newest: latest_version(artifact).map(ViewerVersionRef::Number),
        stops,
        session,
        set_picked,
    }
}
