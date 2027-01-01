//! Pictures of an artifact: the recordings of `picture.ts`, and the cases of `artifact-still.test.ts`,
//! `shown-picture.test.ts` and `image-png.test.ts`, on a page that is scripted here.

use std::collections::VecDeque;
use std::future::ready;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use futures_util::future::join_all;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_app_traits::PartError;
use kangentic_artifacts::canvas::motion_steps::{
    MotionStep, click_script, motion_steps_of, strip_picture, wheel_script,
};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::page::live_page::{LivePage, PageFrame, StillPage, StillPages, StillWork};
use kangentic_artifacts::pictures::picture::{
    DecodedPicture, ENCODE_TIMEOUT, PICTURE_THREAD_TIMEOUT, PictureError, PictureJob,
    PictureThreads, PictureWork, RgbaPicture, Stop, encode_png,
};
use kangentic_artifacts::pictures::picture_size::{PictureCrop, PictureSize, StillPurpose};
use kangentic_artifacts::pictures::talk::{
    BOARD_DRAWN_SCRIPT, CAPTURE_RETRY_BOUND, CAPTURE_RETRY_WAITS, END_ENTRANCES_SCRIPT,
    HOLD_LOOPS_SCRIPT, Part, PictureTarget, VIDEOS_LOADED_SCRIPT, board_drawn, picture_part,
    run_steps, settled_script, show_whole_board,
};
use kangentic_artifacts::pictures::{
    ArtifactPictures, CaptureOrder, DrawError, DrawnPicture, KeptStills, LabeledFrame, NotDrawn,
    PictureFor, PicturePngs, PicturePurpose, Taken, ViewerUrl, capture_cause, drawn_version,
    frame_name, motion_strip, shown_picture,
};
use kangentic_shared_types::{LocalArtifact, Number, ViewerVersionRef};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, timeout};

use super::support::{load, plain_error};

fn blank(width: u32, height: u32) -> RgbaPicture {
    let pixels = usize::try_from(width * height).unwrap();
    RgbaPicture {
        width,
        height,
        rgba: vec![255; pixels * 4],
    }
}

type Log = Arc<Mutex<Vec<Value>>>;

fn answered(answers: &Mutex<VecDeque<Value>>) -> Result<Value> {
    let answer = answers.lock().unwrap().pop_front().unwrap_or(Value::Null);
    match answer.get("throws") {
        Some(message) => Err(plain_error(message.as_str().unwrap())),
        None => Ok(answer),
    }
}

fn answers(list: Option<&Value>) -> Mutex<VecDeque<Value>> {
    let list = list.and_then(Value::as_array).cloned().unwrap_or_default();
    Mutex::new(list.into())
}

/// A frame that gives its answers in turn, and notes what it was asked.
struct ScriptedFrame {
    url: String,
    answers: Mutex<VecDeque<Value>>,
    children: Vec<Arc<dyn PageFrame>>,
    log: Log,
}

#[async_trait]
impl PageFrame for ScriptedFrame {
    fn id(&self) -> &str {
        &self.url
    }

    fn url(&self) -> &str {
        &self.url
    }

    async fn evaluate(&self, script: &str) -> Result<Value> {
        self.log.lock().unwrap().push(json!([self.url, script]));
        answered(&self.answers)
    }

    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>> {
        Ok(self.children.clone())
    }
}

/// The page of a `page-talks` case.
struct ScriptedPage {
    main: Arc<ScriptedFrame>,
    pictures: Mutex<VecDeque<Value>>,
    /// The app ends with the first picture.
    closes: bool,
    log: Log,
}

impl ScriptedPage {
    fn new(page: &Value) -> Self {
        let log = Log::default();
        let frame = |url: &str, list: Option<&Value>, children| {
            Arc::new(ScriptedFrame {
                url: url.to_owned(),
                answers: answers(list),
                children,
                log: Arc::clone(&log),
            })
        };
        let frames = page["frames"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|child| {
                frame(
                    child["url"].as_str().unwrap(),
                    child.get("answers"),
                    Vec::new(),
                ) as Arc<dyn PageFrame>
            });
        Self {
            main: frame("main", page.get("main"), frames.collect()),
            pictures: answers(page.get("pictures")),
            closes: page["closes"] == true,
            log: Arc::clone(&log),
        }
    }
}

fn shown_crop(crop: PictureCrop) -> Value {
    let [x, y, width, height] = [crop.x, crop.y, crop.width, crop.height].map(Number::new);
    json!({ "x": x, "y": y, "width": width, "height": height })
}

#[async_trait]
impl LivePage for ScriptedPage {
    fn is_destroyed(&self) -> bool {
        self.closes
            && self
                .log
                .lock()
                .unwrap()
                .iter()
                .any(|entry| entry[0] == "picture")
    }

    fn url(&self) -> String {
        String::new()
    }

    async fn title(&self) -> String {
        String::new()
    }

    fn main_frame(&self) -> Arc<dyn PageFrame> {
        self.main.clone()
    }

    async fn capture(&self, part: Option<PictureCrop>) -> Result<RgbaPicture> {
        let entry = json!(["picture", part.map(shown_crop)]);
        self.log.lock().unwrap().push(entry);
        let size: (u32, u32) = serde_json::from_value(answered(&self.pictures)?).unwrap();
        Ok(blank(size.0, size.1))
    }
}

impl StillPage for ScriptedPage {
    fn resize(&self, size: PictureSize) {
        let (width, height) = (Number::new(size.width), Number::new(size.height));
        let entry = json!(["resize", { "width": width, "height": height }]);
        self.log.lock().unwrap().push(entry);
    }

    fn failed_frames(&self) -> Vec<String> {
        Vec::new()
    }
}

fn target_of(value: &Value) -> Option<PictureTarget> {
    if let Some(selector) = value.get("selector") {
        return Some(PictureTarget::Selector(
            selector.as_str().unwrap().to_owned(),
        ));
    }
    let side = |name: &str| value.get(name)?.as_f64();
    Some(PictureTarget::Crop(PictureCrop {
        x: side("x")?,
        y: side("y")?,
        width: side("width")?,
        height: side("height")?,
    }))
}

fn purpose_of(name: &Value) -> StillPurpose {
    match name.as_str().unwrap() {
        "card" => StillPurpose::Card,
        "board" => StillPurpose::Board,
        _ => StillPurpose::Copy,
    }
}

async fn asked(page: &ScriptedPage, ask: &Value) -> std::result::Result<Value, DrawError> {
    match ask[0].as_str().unwrap() {
        "drawn" => board_drawn(page, ask[1].as_bool().unwrap()).await,
        "whole-board" => show_whole_board(page, purpose_of(&ask[1])).await?,
        "rect" => {
            let part = picture_part(page, target_of(&ask[1]).as_ref(), None).await?;
            return Ok(match part {
                Part::Crop(crop) => shown_crop(crop),
                Part::Whole | Part::OffBoard => Value::Null,
            });
        }
        _ => {
            let steps: Vec<MotionStep> = serde_json::from_value(ask[1].clone()).unwrap();
            let taken = run_steps(page, &steps, target_of(&ask[2]).as_ref()).await?;
            return Ok(match taken {
                Taken::Drawn(frames) => frames
                    .iter()
                    .map(|LabeledFrame { label, image, late_ms }| {
                        let mut frame = json!({ "label": label, "width": image.width, "height": image.height });
                        if *late_ms > 0 {
                            frame["late"] = json!(true);
                        }
                        frame
                    })
                    .collect(),
                Taken::Not(NotDrawn::OffBoard) => json!({ "notDrawn": "off_board" }),
                Taken::Not(reason) => json!({ "notDrawn": format!("{reason:?}").to_lowercase() }),
            });
        }
    }
    Ok(Value::Null)
}

fn shown_error(error: &DrawError) -> Value {
    let message = error.to_string();
    match error {
        DrawError::Step(miss) => json!({
            "name": "MotionStepMiss", "message": message, "stepIndex": miss.step_index, "reason": miss.reason,
        }),
        DrawError::Selector(miss) => json!({
            "name": "PictureSelectorMiss", "message": message, "reason": format!("{miss:?}").to_lowercase(),
        }),
        DrawError::Capture(_) => json!({ "name": "PictureCaptureFailed", "message": message }),
        DrawError::Other(PartError::Refused(_)) => {
            json!({ "name": "RefusalError", "message": message })
        }
        DrawError::Other(_) => json!({ "name": "Error", "message": message }),
    }
}

#[tokio::test(start_paused = true)]
async fn asks_a_page_what_the_original_asks_it() {
    for case in load("newer/page-talks") {
        let page = ScriptedPage::new(case.raw_argument(0).unwrap());
        let answer = asked(&page, case.raw_argument(1).unwrap()).await;
        let log = page.log.lock().unwrap().clone();
        case.assert_returns(&match answer {
            Ok(answer) => json!({ "answer": answer, "log": log }),
            Err(error) => json!({ "error": shown_error(&error), "log": log }),
        });
    }
}

#[test]
fn reads_steps_and_writes_scripts_as_the_original_does() {
    for case in load("motion-steps") {
        case.assert_returns(&match motion_steps_of(case.raw_argument(0)) {
            Ok(None) => json!({}),
            Ok(Some(steps)) => json!({ "steps": steps }),
            Err(problem) => json!({ "error": problem }),
        });
    }
    for case in load("step-scripts") {
        case.assert_returns(&match case.argument::<MotionStep>(0) {
            MotionStep::Click(selector) => click_script(&selector),
            MotionStep::Wheel(wheel) => wheel_script(&wheel),
            step => panic!("{step:?} has no script"),
        });
    }
    for case in load("page-scripts") {
        case.assert_returns(&[
            END_ENTRANCES_SCRIPT,
            HOLD_LOOPS_SCRIPT,
            BOARD_DRAWN_SCRIPT,
            VIDEOS_LOADED_SCRIPT,
            &settled_script(100),
        ]);
    }
}

#[test]
fn names_what_is_drawn_and_keeps_the_newest_as_the_original_does() {
    for case in load("drawn-versions") {
        let artifact: LocalArtifact = case.argument(0);
        let asked: Option<ViewerVersionRef> = case.argument(1);
        let drawn = drawn_version(&artifact, asked.as_ref()).map(|drawn| {
            let mut query = json!({ "v": drawn.version });
            if let Some(revision) = drawn.revision {
                query["r"] = json!(revision);
            }
            json!({ "query": query, "savedAt": drawn.saved_at })
        });
        case.assert_returns(&drawn);
    }
    for case in load("frame-names") {
        case.assert_returns(&frame_name(&case.argument::<String>(0)));
    }
    for case in load("kept-stills") {
        let mut kept = KeptStills::new(case.argument(0), case.argument(1));
        let steps: Vec<Vec<String>> = case.argument(2);
        let answers = steps.iter().map(|step| match step.as_slice() {
            [_, key, still] => {
                kept.keep(key, still.as_str().into());
                None
            }
            [_, key] => kept.get(key),
            _ => panic!("no such step"),
        });
        case.assert_returns(
            &answers
                .map(|still| still.map(|still| still.to_string()))
                .collect::<Vec<_>>(),
        );
    }
}

#[test]
fn puts_the_pictures_of_a_motion_check_side_by_side() {
    for case in load("motion-strips") {
        let frames: Vec<Value> = case.argument(0);
        let side =
            |frame: &Value, name: &str| u32::try_from(frame[name].as_u64().unwrap()).unwrap();
        let frames: Vec<RgbaPicture> = frames
            .iter()
            .map(|frame| RgbaPicture {
                width: side(frame, "width"),
                height: side(frame, "height"),
                rgba: serde_json::from_value(frame["pixels"].clone()).unwrap(),
            })
            .collect();
        let strip = strip_picture(&frames).unwrap();
        let pixels: String = strip
            .rgba
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        case.assert_returns(
            &json!({ "width": strip.width, "height": strip.height, "pixels": pixels }),
        );
    }
    let frame = |width, height| LabeledFrame {
        label: "rest".to_owned(),
        image: Arc::new(blank(width, height)),
        late_ms: 0,
    };
    let size =
        |frames: &[LabeledFrame]| motion_strip(frames).map(|strip| (strip.width, strip.height));
    // The sizes of the original's own test.
    assert_eq!(size(&[frame(1312, 4000)]), Some((656 + 32, 2000 + 32)));
    assert_eq!(size(&[frame(800, 600)]), Some((832, 632)));
    let wide = [frame(1000, 500), frame(1000, 500), frame(1000, 500)];
    assert_eq!(size(&wide).map(|(width, _)| width), Some(667 * 3 + 64));
    assert_eq!(size(&[]), None);
    let mut broken = blank(10, 10);
    broken.rgba.pop();
    let image = Arc::new(broken);
    let label = "broken".to_owned();
    assert_eq!(
        size(&[LabeledFrame {
            label,
            image,
            late_ms: 0
        }]),
        None
    );
}

const BOARD: &str = "http://127.0.0.1/a/token/v1/index.html";

/// What the fake browser does, and what it saw.
#[derive(Clone)]
struct Stage {
    state: &'static str,
    reason: String,
    board_height: f64,
    board_width: Option<f64>,
    size: PictureSize,
    /// How long the board takes to say it is drawn, or `None` when it cannot.
    drawn_after: Option<Duration>,
    videos_after: Duration,
    empty: bool,
    failures: usize,
    /// How long a picture that fails takes to do so.
    fails_after: Duration,
    /// When each picture was asked for, whatever came of it.
    asked_at: Vec<Instant>,
    /// The app closes its windows with the next picture that fails.
    closes: bool,
    /// How long a picture takes.
    takes: Duration,
    hangs: usize,
    refused: Option<&'static str>,
    failed_frames: Vec<String>,
    settling: Vec<&'static str>,
    resizes: Vec<(f64, f64)>,
    captures: Vec<Option<PictureCrop>>,
    opened: Vec<String>,
    open: usize,
    most_open: usize,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            state: "ready",
            reason: String::new(),
            board_height: 700.0,
            board_width: None,
            size: PictureSize {
                width: 1280.0,
                height: 700.0,
            },
            drawn_after: Some(Duration::ZERO),
            videos_after: Duration::ZERO,
            empty: false,
            failures: 0,
            fails_after: Duration::ZERO,
            asked_at: Vec::new(),
            closes: false,
            takes: Duration::ZERO,
            hangs: 0,
            refused: None,
            failed_frames: Vec::new(),
            settling: Vec::new(),
            resizes: Vec::new(),
            captures: Vec::new(),
            opened: Vec::new(),
            open: 0,
            most_open: 0,
        }
    }
}

#[derive(Clone, Default)]
struct Browser(Arc<Mutex<Stage>>);

impl Browser {
    fn with<T>(&self, change: impl FnOnce(&mut Stage) -> T) -> T {
        change(&mut self.0.lock().unwrap())
    }

    fn seen(&self) -> Stage {
        self.with(|stage| stage.clone())
    }
}

struct StageFrame {
    browser: Browser,
    is_board: bool,
}

#[async_trait]
impl PageFrame for StageFrame {
    fn id(&self) -> &str {
        self.url()
    }

    fn url(&self) -> &str {
        if self.is_board { BOARD } else { "viewer" }
    }

    async fn evaluate(&self, script: &str) -> Result<Value> {
        let stage = self.browser.seen();
        let settled = |what| self.browser.with(|stage| stage.settling.push(what));
        if self.is_board {
            match script {
                VIDEOS_LOADED_SCRIPT => sleep(stage.videos_after).await,
                END_ENTRANCES_SCRIPT => settled("ended"),
                HOLD_LOOPS_SCRIPT => settled("held"),
                _ => {
                    settled("drawn");
                    let Some(after) = stage.drawn_after else {
                        return Ok(json!(false));
                    };
                    sleep(after).await;
                }
            }
            return Ok(json!(true));
        }
        Ok(match script {
            _ if script.contains("stillReason") => json!(stage.reason),
            _ if script.contains("dataset.still ??") => json!(stage.state),
            _ if script.contains("stillHeight") => json!(stage.board_height),
            _ if script.contains("stillWidth") => json!(stage.board_width),
            _ if script.contains("data-still-board] iframe") => json!(BOARD),
            _ if script.contains("innerWidth") => json!([stage.size.width, stage.size.height]),
            _ => json!(true),
        })
    }

    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>> {
        let board = StageFrame {
            browser: self.browser.clone(),
            is_board: true,
        };
        Ok(if self.is_board {
            Vec::new()
        } else {
            vec![Arc::new(board)]
        })
    }
}

struct StagePage(Browser);

#[async_trait]
impl LivePage for StagePage {
    fn is_destroyed(&self) -> bool {
        self.0.with(|stage| stage.closes)
    }

    fn url(&self) -> String {
        String::new()
    }

    async fn title(&self) -> String {
        String::new()
    }

    fn main_frame(&self) -> Arc<dyn PageFrame> {
        Arc::new(StageFrame {
            browser: self.0.clone(),
            is_board: false,
        })
    }

    async fn capture(&self, part: Option<PictureCrop>) -> Result<RgbaPicture> {
        let take = |count: &mut usize| std::mem::replace(count, count.saturating_sub(1)) > 0;
        self.0.with(|stage| stage.asked_at.push(Instant::now()));
        if self.0.with(|stage| take(&mut stage.hangs)) {
            std::future::pending::<()>().await;
        }
        let takes = self.0.with(|stage| stage.takes);
        sleep(takes).await;
        if self.0.with(|stage| take(&mut stage.failures)) {
            let after = self.0.with(|stage| stage.fails_after);
            sleep(after).await;
            return Err(plain_error("UnknownVizError"));
        }
        let size = self.0.with(|stage| {
            stage.captures.push(part);
            stage.size
        });
        // A tenth of the page, so that the tests stay fast.
        let side = |side: f64| {
            (1..=1_000)
                .find(|small| f64::from(*small) * 10.0 >= side)
                .unwrap()
        };
        let empty = self.0.seen().empty;
        Ok(if empty {
            blank(0, 0)
        } else {
            blank(side(size.width) * 10, side(size.height))
        })
    }
}

impl StillPage for StagePage {
    fn resize(&self, size: PictureSize) {
        self.0.with(|stage| {
            stage.size = size;
            stage.resizes.push((size.width, size.height));
        });
    }

    fn failed_frames(&self) -> Vec<String> {
        self.0.seen().failed_frames
    }
}

#[async_trait]
impl StillPages for Browser {
    async fn with_still_page(
        &self,
        url: &str,
        size: PictureSize,
        work: StillWork<'_>,
    ) -> Result<()> {
        self.with(|stage| {
            stage.opened.push(url.to_owned());
            stage.size = size;
            stage.open += 1;
            stage.most_open = stage.most_open.max(stage.open);
        });
        sleep(Duration::from_millis(5)).await;
        let is_refused = self
            .seen()
            .refused
            .is_some_and(|refused| url.contains(refused));
        if !is_refused {
            work(Arc::new(StagePage(self.clone()))).await;
        }
        self.with(|stage| stage.open -= 1);
        if is_refused {
            Err(plain_error("The page did not load"))
        } else {
            Ok(())
        }
    }
}

#[derive(Default)]
struct Reports(Mutex<Vec<Value>>);

impl ErrorReports for Reports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let level = format!("{:?}", details.level).to_lowercase();
        self.0.lock().unwrap().push(json!({
            "name": error.error().name, "tags": details.tags, "fingerprint": details.fingerprint, "level": level,
        }));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct Rig {
    browser: Browser,
    reports: Arc<Reports>,
    pictures: Arc<ArtifactPictures>,
}

fn rig(change: impl FnOnce(&mut Stage)) -> Rig {
    let browser = Browser::default();
    browser.with(change);
    let reports = Arc::new(Reports::default());
    let pages = Arc::new(browser.clone());
    let pictures = ArtifactPictures::new(pages, Arc::new(CaptureOrder::default()), reports.clone());
    Rig {
        browser,
        reports,
        pictures: Arc::new(pictures),
    }
}

fn url_for(name: &'static str) -> ViewerUrl {
    Arc::new(move |query: &[(&str, &str)]| {
        let query: Vec<String> = query
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        format!("http://127.0.0.1/{name}?{}", query.join("&"))
    })
}

fn artifact() -> LocalArtifact {
    let version = |number: u32| json!({ "number": number, "savedAt": format!("2026-12-10T10:00:0{number}.000Z"), "bytes": 10 });
    artifact_with(json!({ "versions": [version(1), version(2)] }))
}

fn artifact_with(values: Value) -> LocalArtifact {
    let mut artifact = json!({
        "id": "aaaaaaaaaaaa", "taskId": "task-1", "name": "Pricing", "kind": "canvas", "original": null,
        "versions": [], "nextVersion": 3, "createdAt": "2026-12-10T10:00:00.000Z",
        "updatedAt": "2026-12-10T10:00:00.000Z",
    });
    let fields = artifact.as_object_mut().unwrap();
    fields.extend(values.as_object().unwrap().clone());
    serde_json::from_value(artifact).unwrap()
}

fn version_one() -> ViewerVersionRef {
    ViewerVersionRef::Number(Number::new(1.0))
}

impl Rig {
    async fn copy_named(
        &self,
        name: &'static str,
        target: Option<&PictureTarget>,
        steps: Option<&[MotionStep]>,
    ) -> std::result::Result<Option<DrawnPicture>, DrawError> {
        let url = ready(Ok(url_for(name)));
        self.pictures
            .picture(
                &artifact(),
                url,
                &version_one(),
                0,
                PictureFor::Copy,
                target,
                steps,
            )
            .await
    }

    async fn copy(&self) -> Option<DrawnPicture> {
        self.copy_named("copy", None, None).await.unwrap()
    }

    async fn still(&self, key: &str, version: Option<&ViewerVersionRef>) -> Option<Arc<str>> {
        let url = ready(Ok(url_for("still")));
        self.pictures
            .still(key, &artifact(), url, version)
            .await
            .unwrap()
    }

    fn sent(&self) -> Vec<Value> {
        self.reports.0.lock().unwrap().clone()
    }
}

/// The size a JPEG says it has.
fn jpeg_size(still: &str) -> (u16, u16) {
    let bytes = BASE64_STANDARD
        .decode(still.strip_prefix("data:image/jpeg;base64,").unwrap())
        .unwrap();
    let frame = bytes
        .windows(2)
        .position(|pair| pair == [0xff, 0xc0])
        .unwrap();
    let number = |at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
    (number(frame + 7), number(frame + 5))
}

#[tokio::test(start_paused = true)]
async fn a_still_shows_its_whole_board_and_only_a_card_is_made_small() {
    let rig = rig(|stage| stage.board_height = 800.0);
    let card = rig.still("card", None).await.unwrap();
    assert_eq!(jpeg_size(&card), (524, 33));
    let large = rig.still("card", Some(&version_one())).await.unwrap();
    assert_eq!(jpeg_size(&large), (1280, 80));
    let seen = rig.browser.seen();
    assert_eq!(seen.resizes, [(1280.0, 800.0), (1280.0, 800.0)]);
    assert!(seen.opened[0].contains("still=1&b=0"), "{}", seen.opened[0]);
    // The second time it is the kept one.
    assert_eq!(rig.still("card", None).await, Some(card));
    assert_eq!(rig.browser.seen().opened.len(), 2);

    rig.browser.with(|stage| stage.board_height = 9_000.0);
    rig.still("long", None).await.unwrap();
    assert_eq!(rig.browser.seen().resizes.last(), Some(&(1280.0, 4_000.0)));
}

#[tokio::test(start_paused = true)]
async fn callers_that_ask_at_once_share_one_still_which_outlives_the_first() {
    let rig = rig(|_| {});
    let (pictures, held) = (Arc::clone(&rig.pictures), artifact());
    let first = tokio::spawn(async move {
        let url = ready(Ok(url_for("still")));
        pictures.still("shared", &held, url, None).await
    });
    sleep(Duration::from_millis(1)).await;
    first.abort();
    let (second, third) = tokio::join!(rig.still("shared", None), rig.still("shared", None));
    assert!(second.is_some());
    assert_eq!(second, third);
    assert_eq!(rig.browser.seen().opened.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_pdf_opens_no_page() {
    let rig = rig(|_| {});
    let version = json!({ "number": 1, "savedAt": "2026-12-10T10:00:01.000Z", "bytes": 1, "pdf": "report.pdf" });
    let pdf = artifact_with(json!({ "versions": [version] }));
    for asked in [None, Some(version_one())] {
        let url = async { panic!("nothing is drawn") };
        assert_eq!(
            rig.pictures
                .still("pdf", &pdf, url, asked.as_ref())
                .await
                .unwrap(),
            None
        );
    }
    assert!(rig.browser.seen().opened.is_empty());
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_board_as_long_as_the_original() {
    for (drawn_after, videos_after, longest) in [
        (Some(0), 0, 0..100),
        (None, 0, 700..900),
        (Some(60_000), 0, 700..900),
        (None, 1_500, 2_200..2_400),
        (None, 60_000, 3_700..3_900),
    ] {
        let rig = rig(|stage| {
            stage.drawn_after = drawn_after.map(Duration::from_millis);
            stage.videos_after = Duration::from_millis(videos_after);
        });
        let started = Instant::now();
        rig.copy().await.unwrap();
        let waited = started.elapsed().as_millis();
        assert!(
            longest.contains(&waited),
            "{waited} ms is not in {longest:?}"
        );
        assert_eq!(rig.browser.seen().settling, ["ended", "held", "drawn"]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_copy_has_the_width_of_its_board_and_names_the_frames_that_did_not_load() {
    let rig = rig(|stage| {
        stage.board_height = 1000.0;
        stage.board_width = Some(800.0);
        stage.failed_frames = [
            "http://127.0.0.1:5/a/t/v1/frames/plan%20card.html",
            "https://example.com/a",
        ]
        .map(str::to_owned)
        .into();
    });
    let copy = rig.copy().await.unwrap();
    assert_eq!(rig.browser.seen().resizes, [(800.0, 625.0)]);
    assert_eq!(
        copy.failed_frames,
        ["frames/plan card.html", "https://example.com/a"]
    );
    let off = target_of(&json!({ "x": 5000, "y": 50, "width": 40, "height": 40 }));
    assert_eq!(
        rig.copy_named("copy", off.as_ref(), None).await.unwrap(),
        None
    );
    assert_eq!(rig.browser.seen().captures.len(), 1);
    assert!(rig.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_motion_check_keeps_the_loops_running_and_gives_its_pictures_in_order() {
    let rig = rig(|_| {});
    let picture = |label: &str| MotionStep::Picture(label.to_owned());
    let steps = [
        picture("rest"),
        MotionStep::Wait(500),
        picture("opened"),
        picture("closed"),
    ];
    let started = Instant::now();
    let drawn = rig
        .copy_named("steps", None, Some(&steps))
        .await
        .unwrap()
        .unwrap();
    assert!(started.elapsed() >= Duration::from_millis(500));
    assert_eq!(rig.browser.seen().settling, ["ended", "drawn"]);
    let frames = drawn.frames.unwrap();
    let labels: Vec<&str> = frames.iter().map(|frame| &*frame.label).collect();
    assert_eq!(labels, ["rest", "opened", "closed"]);
    assert!(Arc::ptr_eq(&drawn.image, &frames[0].image));
}

#[tokio::test(start_paused = true)]
async fn pictures_are_drawn_one_at_a_time_in_the_order_they_were_asked_for() {
    let rig = rig(|stage| stage.refused = Some("broken"));
    let url = url_for("draft");
    let (first, broken, draft, last) = tokio::join!(
        rig.copy_named("first", None, None),
        rig.copy_named("broken", None, None),
        rig.pictures.draft_picture(&url, 2, None, None),
        rig.copy_named("last", None, None),
    );
    assert!(first.unwrap().is_some() && draft.unwrap().is_some() && last.unwrap().is_some());
    assert_eq!(broken.unwrap_err().to_string(), "The page did not load");
    let seen = rig.browser.seen();
    assert_eq!(seen.most_open, 1);
    assert_eq!(seen.opened[2], "http://127.0.0.1/draft?v=1&still=1&b=2");
    let names: Vec<&str> = seen
        .opened
        .iter()
        .map(|url| &url[17..url.find('?').unwrap()])
        .collect();
    assert_eq!(names, ["first", "broken", "draft", "last"]);
}

#[tokio::test(start_paused = true)]
async fn a_picture_that_failed_is_asked_for_again_after_longer_and_longer_waits() {
    // How long each ask came after the one before it, and whether there was a picture at the end.
    let asked = |failures: usize, fails_after: Duration| async move {
        let rig = rig(|stage| {
            stage.failures = failures;
            stage.fails_after = fails_after;
        });
        let drawn = rig.copy_named("copy", None, None).await;
        let asked_at = rig.browser.seen().asked_at;
        let gaps: Vec<Duration> = asked_at.windows(2).map(|pair| pair[1] - pair[0]).collect();
        (gaps, drawn)
    };
    let (gaps, drawn) = asked(2, Duration::ZERO).await;
    assert!(drawn.unwrap().is_some());
    assert_eq!(gaps, CAPTURE_RETRY_WAITS[..2]);

    let (gaps, drawn) = asked(usize::MAX, Duration::ZERO).await;
    assert_eq!(gaps, [100, 200, 400, 800].map(Duration::from_millis));
    let error = drawn.unwrap_err();
    assert_eq!(error.to_string(), "The picture could not be drawn.");
    assert!(matches!(error, DrawError::Capture(cause) if cause.to_string() == "UnknownVizError"));

    // One slow failure still gets its retry, and the bound stops the tries after it.
    let (gaps, drawn) = asked(usize::MAX, CAPTURE_RETRY_BOUND + Duration::from_secs(1)).await;
    assert_eq!((gaps.len(), drawn.is_err()), (1, true));
    // The third failure ends after 1.65 s, and its wait of 0.4 s would pass the bound.
    let (gaps, drawn) = asked(usize::MAX, Duration::from_millis(450)).await;
    assert_eq!(gaps, [550, 650].map(Duration::from_millis));
    assert!(drawn.is_err() && gaps.iter().sum::<Duration>() <= CAPTURE_RETRY_BOUND);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_the_app_closed_is_not_asked_again_and_no_defect() {
    let rig = rig(|stage| {
        stage.failures = usize::MAX;
        stage.closes = true;
    });
    let error = rig.copy_named("copy", None, None).await.unwrap_err();
    assert!(
        matches!(&error, DrawError::Other(PartError::Refused(words)) if words == "Kangentic is closing its windows. Try again."),
        "{error:?}"
    );
    assert_eq!(rig.browser.seen().asked_at.len(), 1);
    assert_eq!(rig.sent(), Vec::<Value>::new());
}

#[tokio::test(start_paused = true)]
async fn a_picture_of_a_motion_check_says_how_late_it_is() {
    let steps: Vec<MotionStep> =
        serde_json::from_value(json!([{ "picture": "rest" }, { "picture": "after" }])).unwrap();
    for (failures, late) in [(0, 0), (1, 100), (2, 300)] {
        let rig = rig(|stage| stage.failures = failures);
        let drawn = rig.copy_named("copy", None, Some(&steps)).await;
        let frames = drawn.unwrap().unwrap().frames.unwrap();
        let late_ms: Vec<u64> = frames.iter().map(|frame| frame.late_ms).collect();
        assert_eq!(late_ms, [late, 0]);
    }
}

#[test]
fn a_report_names_the_cause_of_a_failed_picture_by_a_fixed_word() {
    let causes = [
        ("Unable to capture screenshot", "unable_to_capture"),
        ("Cannot take screenshot with 0 width.", "no_size"),
        ("Cannot take screenshot with 0 height.", "no_size"),
        ("Not attached to an active page", "page_not_active"),
        ("target closed while handling command", "page_closed"),
        ("Object has been destroyed", "page_closed"),
        ("https://acme.example is down", "other"),
    ];
    for (words, cause) in causes {
        assert_eq!(capture_cause(&plain_error(words)), cause, "{words}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_line_of_slow_pictures_still_draws_one_at_a_time() {
    // The last one waits for two minutes, which is longer than a picture that hangs holds up the next.
    let rig = rig(|stage| stage.takes = Duration::from_secs(40));
    let names = ["a", "b", "c", "d"];
    let pictures = names.map(|name| rig.copy_named(name, None, None));
    for drawn in join_all(pictures).await {
        assert!(drawn.unwrap().is_some());
    }
    let seen = rig.browser.seen();
    assert_eq!((seen.opened.len(), seen.most_open), (4, 1));
}

#[tokio::test(start_paused = true)]
async fn a_picture_that_hangs_holds_the_next_for_a_minute() {
    let rig = rig(|_| {});
    rig.browser.with(|stage| stage.hangs = 1);
    let started = Instant::now();
    let hung = async {
        tokio::select! {
            _ = rig.copy_named("hung", None, None) => panic!("it never ends"),
            () = sleep(Duration::from_secs(90)) => {}
        }
    };
    let second = async {
        assert!(
            rig.copy_named("second", None, None)
                .await
                .unwrap()
                .is_some()
        );
        started.elapsed()
    };
    let ((), waited) = tokio::join!(hung, second);
    assert!((60..62).contains(&waited.as_secs()), "{waited:?}");
}

#[tokio::test(start_paused = true)]
async fn a_capture_that_is_given_up_lets_nobody_past_the_running_one() {
    let order = CaptureOrder::default();
    let started = Instant::now();
    let running = order.run(sleep(Duration::from_secs(10)));
    let given_up = timeout(Duration::from_secs(1), order.run(ready(())));
    let last = async {
        order.run(ready(())).await;
        started.elapsed().as_secs()
    };
    let ((), given_up, waited) = tokio::join!(running, given_up, last);
    assert!(given_up.is_err());
    assert_eq!(waited, 10);
}

#[tokio::test(start_paused = true)]
async fn a_minute_counts_from_when_a_picture_began_and_not_from_when_the_next_was_asked_for() {
    let order = CaptureOrder::default();
    let started = Instant::now();
    let hung = timeout(
        Duration::from_secs(300),
        order.run(std::future::pending::<()>()),
    );
    let next = async {
        sleep(Duration::from_secs(50)).await;
        order.run(ready(())).await;
        started.elapsed().as_secs()
    };
    let (hung, waited) = tokio::join!(hung, next);
    assert!(hung.is_err());
    assert_eq!(waited, 60);
}

#[tokio::test(start_paused = true)]
async fn a_picture_that_did_not_draw_is_reported_for_what_it_was_for() {
    let failed = |stage: &mut Stage| {
        stage.state = "failed";
        "load_failed".clone_into(&mut stage.reason);
    };
    for picture_for in ["card", "board", "copy", "agent"] {
        let rig = rig(failed);
        let is_none = match picture_for {
            "card" => rig.still("card", None).await.is_none(),
            "board" => rig.still("board", Some(&version_one())).await.is_none(),
            "copy" => rig.copy().await.is_none(),
            _ => {
                let url = url_for("draft");
                let draft = rig.pictures.draft_picture(&url, 0, None, None);
                draft.await.unwrap().is_none()
            }
        };
        assert!(is_none);
        let sent = rig.sent();
        assert_eq!(sent.len(), 1);
        let tags = &sent[0]["tags"];
        assert_eq!(tags["picture_for"], picture_for);
        assert_eq!(tags["picture_outcome"], "failed");
        assert_eq!(tags["picture_reason"], "load_failed");
        assert_eq!(
            sent[0]["fingerprint"],
            json!(["artifact-picture", picture_for, "failed"])
        );
        assert_eq!(
            sent[0]["level"],
            if picture_for == "copy" {
                "error"
            } else {
                "warning"
            }
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_report_holds_no_words_of_the_page_and_a_version_that_is_gone_sends_none() {
    let outcome = |change: fn(&mut Stage)| async move {
        let rig = rig(change);
        assert!(rig.copy().await.is_none());
        let sent = rig.sent();
        sent.first().map(|report| {
            let tag = |name: &str| report["tags"][name].as_str().map(str::to_owned);
            (tag("picture_outcome").unwrap(), tag("picture_reason"))
        })
    };
    let expected =
        |outcome: &str, reason: Option<&str>| Some((outcome.to_owned(), reason.map(str::to_owned)));
    let written = outcome(|stage| {
        stage.state = "failed";
        "acme.example is down".clone_into(&mut stage.reason);
    });
    assert_eq!(written.await, expected("failed", Some("unknown")));
    let late = outcome(|stage| stage.state = "");
    assert_eq!(late.await, expected("timed_out", None));
    assert_eq!(
        outcome(|stage| stage.empty = true).await,
        expected("empty", None)
    );
    let gone = outcome(|stage| {
        stage.state = "failed";
        "not_found".clone_into(&mut stage.reason);
    });
    assert_eq!(gone.await, None);
}

/// Notes what it is asked for, and answers or fails.
struct Encoder {
    answers: bool,
    asked: Mutex<usize>,
}

impl PictureWork for Encoder {
    fn run(
        &self,
        job: PictureJob,
        _stop: &Stop,
    ) -> std::result::Result<DecodedPicture, PictureError> {
        *self.asked.lock().unwrap() += 1;
        let shape = job.bitmap.unwrap();
        assert_eq!(
            job.bytes.len(),
            usize::try_from(shape.width * shape.height * 4).unwrap()
        );
        if !self.answers {
            return Err(PictureError::Encoding("bug".to_owned()));
        }
        Ok(DecodedPicture {
            png: b"thread".to_vec(),
            width: shape.width,
            height: shape.height,
        })
    }
}

#[tokio::test]
async fn a_png_is_made_without_the_thread_when_that_fails_and_the_failure_is_reported() {
    for answers in [true, false] {
        let work = Arc::new(Encoder {
            answers,
            asked: Mutex::default(),
        });
        let threads = PictureThreads::new(work.clone(), PICTURE_THREAD_TIMEOUT, ENCODE_TIMEOUT);
        let reports = Arc::new(Reports::default());
        let pngs = PicturePngs::new(Arc::new(threads), reports.clone());
        let picture = Arc::new(blank(3, 2));
        let png = pngs.png(&picture, PicturePurpose::Agent).await.unwrap();
        let sent = reports.0.lock().unwrap().clone();
        if answers {
            assert_eq!(png, b"thread");
            assert!(sent.is_empty());
        } else {
            assert_eq!(png, encode_png(&picture).unwrap());
            let expected = [
                ("stage", "encode"),
                ("thread_outcome", "failed"),
                ("thread_error", "Error"),
                ("caller", "agent"),
                ("ran_for", "<1s"),
            ];
            for (name, value) in expected {
                assert_eq!(sent[0]["tags"][name], value);
            }
            assert_eq!(sent[0]["level"], "warning");
        }
        assert_eq!(
            pngs.png(&Arc::new(blank(0, 0)), PicturePurpose::Copy)
                .await
                .unwrap(),
            b""
        );
        assert_eq!(*work.asked.lock().unwrap(), 1);
    }
}

/// The words are those of `PicturePurpose` in `image-png.ts`.
#[tokio::test]
async fn the_report_of_a_failed_png_names_what_it_was_for() {
    for (purpose, word) in [
        (PicturePurpose::Agent, "agent"),
        (PicturePurpose::AgentSized, "agent_sized"),
        (PicturePurpose::MotionStep, "motion_step"),
        (PicturePurpose::MotionStrip, "motion_strip"),
        (PicturePurpose::Copy, "copy"),
        (PicturePurpose::LinkOriginal, "link_original"),
    ] {
        let work = Arc::new(Encoder {
            answers: false,
            asked: Mutex::default(),
        });
        let threads = PictureThreads::new(work, PICTURE_THREAD_TIMEOUT, ENCODE_TIMEOUT);
        let reports = Arc::new(Reports::default());
        let pngs = PicturePngs::new(Arc::new(threads), reports.clone());
        pngs.png(&Arc::new(blank(3, 2)), purpose).await.unwrap();
        let sent = reports.0.lock().unwrap().clone();
        assert_eq!(sent[0]["tags"]["caller"], word);
    }
}

#[tokio::test(start_paused = true)]
async fn a_still_of_a_version_that_is_gone_is_none_and_opens_no_page() {
    let rig = rig(|_| {});
    let gone = ViewerVersionRef::Number(Number::new(9.0));
    assert_eq!(rig.still("gone", Some(&gone)).await, None);
    let url = ready(Ok(url_for("copy")));
    let picture = rig
        .pictures
        .picture(&artifact(), url, &gone, 0, PictureFor::Copy, None, None)
        .await;
    assert_eq!(picture.unwrap(), None);
    assert!(rig.browser.seen().opened.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_copy_of_a_part_takes_that_part_and_of_a_part_off_the_board_takes_nothing() {
    let part = |x: f64| {
        PictureTarget::Crop(PictureCrop {
            x,
            y: 100.0,
            width: 200.0,
            height: 50.0,
        })
    };
    let steps = motion_steps_of(Some(&json!([{ "picture": "first" }])))
        .unwrap()
        .unwrap();
    let on_board = rig(|_| {});
    let target = part(100.0);
    let drawn = on_board
        .copy_named("copy", Some(&target), None)
        .await
        .unwrap();
    assert!(drawn.is_some());
    let captures = on_board.browser.seen().captures;
    assert!(captures[0].is_some_and(|crop| crop.width < 1280.0));

    let off_board = rig(|_| {});
    let target = part(5_000.0);
    let drawn = off_board
        .copy_named("copy", Some(&target), Some(&steps))
        .await;
    assert_eq!(drawn.unwrap(), None);
    assert!(off_board.browser.seen().captures.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_step_whose_target_is_no_selector_is_named() {
    let frames = r#"[{"src":"board","x":0,"y":0,"zoom":1,"shown":1}]"#;
    let page = ScriptedPage::new(&json!({
        "main": [[1280, 700], null, frames],
        "frames": [{ "url": "board", "answers": ["invalid"] }],
    }));
    let steps = motion_steps_of(Some(&json!([{ "picture": "first" }])))
        .unwrap()
        .unwrap();
    let target = PictureTarget::Selector(":::".to_owned());
    let error = run_steps(&page, &steps, Some(&target)).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "Step 0 names something that is not a CSS selector."
    );
}

#[tokio::test]
async fn a_shown_picture_fits_an_answer() {
    let shown = |width, height, bytes: usize, over_link| async move {
        let picture = Arc::new(blank(width, height));
        let full = || ready(Ok(vec![0; bytes]));
        let sized = |sized: Arc<RgbaPicture>| {
            assert!(sized.width.max(sized.height) == 2000);
            ready(Ok(vec![0; bytes]))
        };
        let shown = shown_picture(&picture, full, over_link, sized)
            .await
            .unwrap()
            .unwrap();
        let value = serde_json::to_value(&shown).unwrap();
        (
            shown.width,
            shown.height,
            value["mimeType"].as_str().unwrap().to_owned(),
            shown.base64.len(),
        )
    };
    let png = |width, height| (width, height, "image/png".to_owned(), 1336);
    assert_eq!(shown(1280, 640, 1_000, false).await, png(1280, 640));
    assert_eq!(shown(3840, 900, 1_000, false).await, png(2000, 469));
    assert_eq!(shown(1280, 6400, 1_000, false).await, png(400, 2000));
    assert_eq!(shown(1280, 640, 4_000_000, false).await.2, "image/jpeg");
    assert_eq!(shown(1280, 640, 800_000, false).await.2, "image/png");
    let over_link = shown(1280, 640, 800_000, true).await;
    assert_eq!(over_link.2, "image/jpeg");
    assert!(over_link.3 < 1024 * 1024);

    // Noise, which no JPEG makes small.
    let mut state = 1_u32;
    let mut noise = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state.to_be_bytes()[0]
    };
    let picture = RgbaPicture {
        width: 1500,
        height: 1500,
        rgba: (0..1500 * 1500 * 4).map(|_| noise()).collect(),
    };
    let full = || ready(Ok(vec![0; 800_000]));
    let picture = Arc::new(picture);
    let answer = shown_picture(&picture, full, true, |_| ready(Ok(Vec::new())));
    assert_eq!(answer.await.unwrap(), None);
}

#[tokio::test]
async fn pixels_that_do_not_fill_their_size_are_an_error_and_reach_no_thread() {
    let work = Arc::new(Encoder {
        answers: true,
        asked: Mutex::default(),
    });
    let threads = PictureThreads::new(work.clone(), PICTURE_THREAD_TIMEOUT, ENCODE_TIMEOUT);
    let pngs = PicturePngs::new(Arc::new(threads), Arc::new(Reports::default()));
    let mut short = blank(3, 2);
    short.rgba.truncate(5);
    let png = pngs.png(&Arc::new(short), PicturePurpose::Copy).await;
    assert!(png.is_err());
    assert_eq!(*work.asked.lock().unwrap(), 0);
}
