//! Shows a version: reads its boards, keeps the ones on screen that did not change, and mounts the rest.

use std::rc::Rc;

use kangentic_shared_content::artifacts::canvas_manifest::{
    CANVAS_MANIFEST_FILE, CanvasBoard, parse_canvas_manifest,
};
use kangentic_shared_content::artifacts::local_artifacts::{
    ORIGINAL_FOLDER, VERSION_DIGEST_ROUTE, parse_version_digest, version_url_segment,
};
use kangentic_shared_content::artifacts::viewer_protocol::{
    ViewerEvent, ViewerShowFailure, ViewerShowResult, ViewerViewState, is_viewer_pdf_file,
};
use kangentic_shared_domain::js::encode_uri_component;
use kangentic_shared_types::{Is, LocalArtifactKind, Number, ViewerVersionRef};

use super::boards::{ShownVersion, number_of_index};
use super::place::{BoardAnchor, BoardFit, KeptPlace, bare};
use super::{Answer, DigestRead, Fetch, Fetched, Page, Timer, Viewer, json, px, requests};
use crate::board_reuse::{ShownBoard, boards_to_keep};
use crate::loose::{Loose, number_of};

/// How long a show waits to learn which boards did not change.
const DIGEST_WAIT_MAX_MS: f64 = 500.0;

/// A show on its way.
pub(super) struct PendingShow {
    version: ViewerVersionRef,
    request: Loose,
    folder_url: String,
    digest: Option<u32>,
    /// `None` for a page.
    boards: Option<Vec<CanvasBoard>>,
    /// The digests it waits for. `None` while it waits for its manifest.
    waits_for: Option<Vec<u32>>,
    answer: Answer,
}

fn failure(reason: ViewerShowFailure, detail: Option<String>) -> ViewerShowResult {
    ViewerShowResult::Failed {
        ok: Is,
        reason,
        detail,
    }
}

/// A version's revision, which is part of its address.
fn revision(value: &Loose) -> Option<&str> {
    let is_revision = |text: &&str| {
        (1..=12).contains(&text.len())
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'z'))
    };
    value.as_text().filter(is_revision)
}

impl<P: Page> Viewer<P> {
    /// Shows the version the page's address names, when it names one. A picture is taken of such a page.
    pub fn open_address(&mut self) {
        let Some(version) = self.page.query("v") else {
            return;
        };
        let version = if version == "original" {
            Loose::Text(version)
        } else {
            Loose::Number(number_of(&version))
        };
        self.still.on = self.page.query("still").as_deref() == Some("1");
        if self.still.on {
            let is_index = |text: &String| {
                (1..=4).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
            };
            let board = self.page.query("b").filter(is_index);
            self.still.alone = board.and_then(|board| board.parse().ok());
            self.still.generation = Some(self.show_generation + 1);
            self.page.set_attribute(&self.root, "data-still", "pending");
        }
        let request = [
            ("version", version),
            ("pdf", self.page.query("pdf").into()),
            ("revision", self.page.query("r").into()),
        ];
        let request = Loose::Record(request.map(|(key, value)| (key.to_owned(), value)).into());
        self.show(&request, Box::new(|_| {}));
    }

    fn finish(&mut self, generation: u32, result: &ViewerShowResult, answer: Answer) {
        if self.still.generation == Some(generation) {
            self.on_still_shown(result);
        }
        answer(json(result));
    }

    fn fail(
        &mut self,
        generation: u32,
        version: Option<ViewerVersionRef>,
        reason: ViewerShowFailure,
        detail: Option<String>,
        answer: Answer,
    ) {
        if generation == self.show_generation {
            self.show_picture(&Loose::Null);
            self.emit(ViewerEvent::Failed {
                version,
                reason,
                detail: detail.clone(),
            });
        }
        self.finish(generation, &failure(reason, detail), answer);
    }

    pub(super) fn show(&mut self, request: &Loose, answer: Answer) {
        self.show_generation += 1;
        let generation = self.show_generation;
        let Some(version) = requests::version_ref(request.get("version")) else {
            self.fail(generation, None, ViewerShowFailure::NotFound, None, answer);
            return;
        };
        self.labels.take(request.get("labels"));
        self.insets = requests::insets(request.get("insets"));
        let Some(base_url) = self.base_url.clone() else {
            self.fail(
                generation,
                Some(version),
                ViewerShowFailure::NoToken,
                None,
                answer,
            );
            return;
        };
        let revision = revision(request.get("revision"));
        let folder = match version {
            ViewerVersionRef::Original(_) => ORIGINAL_FOLDER.to_owned(),
            ViewerVersionRef::Number(number) => version_url_segment(number, revision),
        };
        let folder_url = format!("{base_url}{folder}/");
        let is_pdf = request.get("pdf").as_text().is_some_and(is_viewer_pdf_file);
        let digest = match version {
            ViewerVersionRef::Number(number) if !self.still.on && !is_pdf => {
                Some(self.start_digest(number, revision))
            }
            _ => None,
        };
        let manifest_url = format!("{folder_url}{CANVAS_MANIFEST_FILE}");
        let pending = PendingShow {
            version,
            request: request.clone(),
            folder_url,
            digest,
            boards: None,
            waits_for: None,
            answer,
        };
        self.shows.insert(generation, pending);
        if request.get("kind").as_text() == Some("page") {
            self.wait_for_digests(generation);
        } else {
            self.page
                .fetch(&manifest_url, false, Fetch::Manifest(generation));
        }
    }

    fn start_digest(&mut self, number: Number, revision: Option<&str>) -> u32 {
        self.next_digest += 1;
        let id = self.next_digest;
        let token = self.token.as_deref();
        let token = token.filter(|_| self.page.query("keep").as_deref() == Some("1"));
        let read = DigestRead {
            value: None,
            landed: token.is_none(),
        };
        self.digests.insert(id, read);
        if let Some(token) = token {
            let version = version_url_segment(number, revision);
            let url = self
                .page
                .resolve(&format!("../{VERSION_DIGEST_ROUTE}/{token}/{version}"));
            self.page.fetch(&url, true, Fetch::Digest(id));
        }
        id
    }

    pub fn on_fetched(&mut self, fetch: Fetch, fetched: Option<Fetched>) {
        match fetch {
            Fetch::Manifest(generation) => self.on_manifest(generation, fetched),
            Fetch::Digest(id) => {
                let Some(read) = self.digests.get_mut(&id) else {
                    return;
                };
                let ok = fetched.filter(|answer| (200..300).contains(&answer.status));
                let value = ok.and_then(|answer| serde_json::from_str(&answer.text).ok());
                read.value = value.and_then(|value| parse_version_digest(&value));
                read.landed = true;
                let waiting: Vec<u32> = self.shows.keys().copied().collect();
                for generation in waiting {
                    self.finish_once_landed(generation);
                }
            }
        }
    }

    fn on_manifest(&mut self, generation: u32, fetched: Option<Fetched>) {
        let read = match fetched {
            Some(answer) if answer.status == 404 => Ok(None),
            Some(answer) if (200..300).contains(&answer.status) => {
                let parsed = parse_canvas_manifest(&answer.text);
                let failed =
                    |error: kangentic_shared_content::artifacts::canvas_manifest::CanvasManifestError| {
                        (ViewerShowFailure::BadManifest, Some(error.to_string()))
                    };
                parsed.map(|manifest| Some(manifest.boards)).map_err(failed)
            }
            _ => Err((ViewerShowFailure::LoadFailed, None)),
        };
        let Some(mut pending) = self.shows.remove(&generation) else {
            return;
        };
        let is_canvas = pending.request.get("kind").as_text() == Some("canvas");
        let version = Some(pending.version.clone());
        match read {
            _ if generation != self.show_generation => {
                let replaced = failure(ViewerShowFailure::LoadFailed, None);
                self.finish(generation, &replaced, pending.answer);
            }
            Err((reason, detail)) => self.fail(generation, version, reason, detail, pending.answer),
            Ok(None) if is_canvas => {
                self.fail(
                    generation,
                    version,
                    ViewerShowFailure::NotFound,
                    None,
                    pending.answer,
                );
            }
            Ok(boards) => {
                pending.boards = boards;
                self.shows.insert(generation, pending);
                self.wait_for_digests(generation);
            }
        }
    }

    /// The version on screen, when any of its boards may be kept.
    fn version_to_keep_from(&self, on_canvas: bool) -> Option<Rc<ShownVersion<P::Node>>> {
        let shown = if self.leaving.is_empty() {
            &self.mounted_version
        } else {
            &self.leaving_version
        };
        let may_keep = |shown: &&Rc<ShownVersion<P::Node>>| {
            !self.still.on
                && shown.digest.is_some()
                && shown.on_canvas == on_canvas
                && shown.labels == self.labels
                && shown
                    .boards
                    .iter()
                    .any(|entry| entry.is_ready() && !entry.played.get())
        };
        shown.as_ref().filter(may_keep).cloned()
    }

    /// Gives both versions' digests a moment, when there is a board they could save from loading again.
    fn wait_for_digests(&mut self, generation: u32) {
        let Some(pending) = self.shows.get(&generation) else {
            return;
        };
        let (digest, on_canvas) = (pending.digest, pending.boards.is_some());
        let both = || {
            let shown = self.version_to_keep_from(on_canvas)?.digest?;
            Some(vec![digest?, shown])
        };
        let waits_for = both().unwrap_or_default();
        let waits = !waits_for.is_empty();
        if let Some(pending) = self.shows.get_mut(&generation) {
            pending.waits_for = Some(waits_for);
        }
        if waits {
            self.page
                .start_timer(Timer::Digests(generation), DIGEST_WAIT_MAX_MS);
        }
        self.finish_once_landed(generation);
    }

    fn finish_once_landed(&mut self, generation: u32) {
        let has_landed = |id: &u32| self.digests.get(id).is_none_or(|read| read.landed);
        let waits_for = self
            .shows
            .get(&generation)
            .and_then(|pending| pending.waits_for.as_ref());
        if waits_for.is_some_and(|ids| ids.iter().all(has_landed)) {
            self.finish_show(generation);
        }
    }

    /// Draws a show whose boards are known.
    pub(super) fn finish_show(&mut self, generation: u32) {
        self.page.stop_timer(Timer::Digests(generation));
        let Some(pending) = self.shows.remove(&generation) else {
            return;
        };
        if generation != self.show_generation {
            let replaced = failure(ViewerShowFailure::LoadFailed, None);
            self.finish(generation, &replaced, pending.answer);
            return;
        }
        let PendingShow {
            version,
            request,
            folder_url,
            digest,
            boards,
            answer,
            ..
        } = pending;
        self.hear_motion(request.get("reduceMotion"));
        let kept = self.place_to_keep();
        self.keep_shown_boards();
        self.clear_artifact();

        let pdf = request
            .get("pdf")
            .as_text()
            .filter(|pdf| is_viewer_pdf_file(pdf));
        if let (None, Some(pdf)) = (&boards, pdf) {
            self.show_pdf(&format!("{folder_url}{}", encode_uri_component(pdf)));
            self.finish_shown(generation, version, LocalArtifactKind::Page, 0, answer);
            return;
        }
        let on_canvas = boards.is_some();
        let mut boards = boards.unwrap_or_else(|| vec![self.page_board()]);
        if let Some(alone) = self.still.alone {
            boards = boards.into_iter().skip(alone).take(1).collect();
            if boards.is_empty() {
                self.fail(
                    generation,
                    Some(version),
                    ViewerShowFailure::NotFound,
                    None,
                    answer,
                );
                return;
            }
        }
        self.start_drawing();
        self.mount(boards, &folder_url, on_canvas, digest);
        let is_beside = request.get("beside").as_text() == Some("original");
        if let (true, ViewerVersionRef::Number(_), Some(base_url)) =
            (is_beside, &version, &self.base_url)
        {
            self.beside = Some(self.mount_beside(&format!("{base_url}{ORIGINAL_FOLDER}/")));
        }
        self.drop_leaving_once_drawn();
        if self.leaving.is_empty() && !self.still.on {
            self.hide_boards_until_drawn();
        }
        self.opening = true;
        self.lay_out_boards();
        if !self.restore_view(request.get("view")) {
            if self.opens {
                self.open_view();
            } else {
                self.keep_place(&kept);
            }
        }
        self.page.focus(&self.canvas);
        let kind = if on_canvas {
            LocalArtifactKind::Canvas
        } else {
            LocalArtifactKind::Page
        };
        self.finish_shown(generation, version, kind, self.mounted.len(), answer);
    }

    fn finish_shown(
        &mut self,
        generation: u32,
        version: ViewerVersionRef,
        kind: LocalArtifactKind,
        boards: usize,
        answer: Answer,
    ) {
        let boards = number_of_index(boards);
        self.emit(ViewerEvent::Loaded {
            version,
            kind,
            boards,
        });
        let result = ViewerShowResult::Shown {
            ok: Is,
            kind,
            boards,
        };
        self.finish(generation, &result, answer);
    }

    /// The place the next version takes over. It is this one's, or the one this had before it moved to show its
    /// marks.
    fn place_to_keep(&mut self) -> KeptPlace {
        let (place, restore_target) = match &self.before_marks {
            Some(before) => {
                self.opens = before.opens;
                (before.place.clone(), before.restore_target)
            }
            None => {
                let place = KeptPlace {
                    view: self.view,
                    fit: self.fit,
                    board_fit: self.board_fit.clone(),
                    centered: self.centered,
                    anchor: self.restore_anchor.clone(),
                };
                (place, self.restore_target)
            }
        };
        let view = bare(&restore_target.unwrap_or(place.view));
        let fitted = place.board_fit.as_ref();
        let anchor = self.anchor_to_keep(&view, place.anchor, restore_target.is_some(), fitted);
        KeptPlace {
            view,
            anchor,
            ..place
        }
    }

    /// The board that a kept place holds on in the next version, read before this one's boards go. `already` is the
    /// one it holds on so far, and `grows` says that it still waits for its boards to grow.
    fn anchor_to_keep(
        &self,
        view: &ViewerViewState,
        already: Option<BoardAnchor>,
        grows: bool,
        fitted: Option<&BoardFit>,
    ) -> Option<BoardAnchor> {
        if !self.leaving.is_empty() {
            return already;
        }
        if let Some(fitted) = fitted {
            return self.anchor_on(self.position_of(&fitted.file)?, view.y.get());
        }
        if !grows {
            return self.anchor_at(view);
        }
        if self.opening {
            return already;
        }
        // A place the app sent holds on no board yet.
        let Some(already) = already else {
            return self.anchor_at(view);
        };
        match self.board_held_by(&already) {
            Some(held) => self.anchor_on(held.index, view.y.get()),
            // It waits on for a version that has one of its boards.
            None => Some(already),
        }
    }

    fn mount(
        &mut self,
        boards: Vec<CanvasBoard>,
        folder_url: &str,
        on_canvas: bool,
        digest: Option<u32>,
    ) {
        let shown = self.version_to_keep_from(on_canvas);
        let keep = shown.as_ref().map(|shown| {
            let entries: Vec<ShownBoard<'_>> = shown
                .boards
                .iter()
                .map(|entry| ShownBoard {
                    board: &entry.board,
                    loaded: entry.is_ready(),
                    played: entry.played.get(),
                })
                .collect();
            let digest_of = |id: Option<u32>| self.digests.get(&id?)?.value.as_ref();
            boards_to_keep(
                &entries,
                digest_of(shown.digest),
                &boards,
                digest_of(digest),
            )
        });
        let mut keep = keep.unwrap_or_default().into_iter();
        let mut mounted = Vec::with_capacity(boards.len());
        for board in boards {
            let kept = keep.next().flatten();
            let kept = kept.and_then(|index| shown.as_ref()?.boards.get(index).cloned());
            mounted.push(match kept {
                Some(kept) => kept,
                None => self.mount_board(board, folder_url, on_canvas),
            });
        }
        self.mounted.clone_from(&mounted);
        self.mounted_version = Some(Rc::new(ShownVersion {
            boards: mounted,
            on_canvas,
            labels: self.labels.clone(),
            digest,
        }));
        let versions = [&self.mounted_version, &self.leaving_version];
        let used: Vec<u32> = versions
            .into_iter()
            .flatten()
            .filter_map(|version| version.digest)
            .chain(self.shows.values().filter_map(|pending| pending.digest))
            .collect();
        self.digests.retain(|id, _| used.contains(id));
    }

    fn show_pdf(&mut self, url: &str) {
        self.drop_leaving();
        self.show_picture(&Loose::Null);
        self.page_showing = true;
        self.page.set_attribute(&self.canvas, "hidden", "");
        self.page.remove_attribute(&self.document, "hidden");
        self.place_pdf();
        self.page.set_attribute(&self.document, "src", url);
    }

    pub(super) fn place_pdf(&self) {
        let (top, bottom) = (self.insets.top.get(), self.insets.bottom.get());
        self.page.set_style(&self.document, "top", &px(top));
        let height = format!("calc(100% - {})", px(top + bottom));
        self.page.set_style(&self.document, "height", &height);
    }
}
