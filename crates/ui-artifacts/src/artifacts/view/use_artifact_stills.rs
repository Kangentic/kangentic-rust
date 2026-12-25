//! The pictures of artifacts, drawn a few at once.

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{LocalArtifact, ViewerVersionRef};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::local_artifacts::artifact_still_key;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;

use crate::app::{ArtifactsApp, use_artifacts_app};

/// Each one mostly waits for its page to settle. 13 pictures took 11.3 seconds one after another, 3.5 seconds
/// four at once and 1.9 seconds eight at once.
const STILLS_AT_ONCE: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactStillRequest {
    pub artifact: LocalArtifact,
    /// A version's own picture. Without one it is the picture on the artifact's card.
    pub version: Option<ViewerVersionRef>,
}

/// The pictures that wait, and those being drawn. A clone is the same queue.
#[derive(Clone, Default)]
pub struct StillQueue(Rc<Stills>);

#[derive(Default)]
struct Stills {
    /// Each with the project it is of. A worker outlives a change of project.
    waiting: RefCell<VecDeque<(String, ArtifactStillRequest)>>,
    running: Cell<usize>,
    drawing: RefCell<HashSet<String>>,
}

impl StillQueue {
    /// Draws these in order. They take the place of those that still wait, and never add to how many are drawn
    /// at once.
    pub fn ask(&self, app: &ArtifactsApp, project_id: &str, requests: &[ArtifactStillRequest]) {
        let jobs = requests
            .iter()
            .map(|request| (project_id.to_owned(), request.clone()));
        self.0.waiting.replace(jobs.collect());
        while self.0.running.get() < STILLS_AT_ONCE && !self.0.waiting.borrow().is_empty() {
            drop(app.start(self.clone().draw_waiting(app.clone())));
        }
    }

    /// Forgets those that still wait.
    pub fn clear(&self) {
        self.0.waiting.take();
    }

    async fn draw_waiting(self, app: ArtifactsApp) {
        let Self(stills) = self;
        stills.running.set(stills.running.get() + 1);
        loop {
            let next = stills.waiting.borrow_mut().pop_front();
            let Some((project_id, ArtifactStillRequest { artifact, version })) = next else {
                break;
            };
            let still_key = artifact_still_key(&project_id, &artifact, version.as_ref());
            let key = format!("{still_key}:{}", artifact.updated_at);
            // Asked for again while it is drawn: the first one draws it.
            if !stills.drawing.borrow_mut().insert(key.clone()) {
                continue;
            }
            app.local_artifacts
                .load_still(&project_id, &artifact, version)
                .await;
            stills.drawing.borrow_mut().remove(&key);
        }
        stills.running.set(stills.running.get() - 1);
    }
}

/// Draws these pictures. Keep `requests` the same as long as it asks for the same pictures. `None` asks for none.
pub fn use_artifact_stills(project_id: &str, requests: Option<Shared<Vec<ArtifactStillRequest>>>) {
    let app = use_artifacts_app();
    let queue = use_hook(StillQueue::default);
    use_effect_on(
        (project_id.to_owned(), requests),
        move |(project_id, requests)| {
            let requests = requests.as_ref()?;
            queue.ask(&app, project_id, requests);
            Some(Subscription::new(move || queue.clear()))
        },
    );
}
