//! What a Publish writes: the recordings of `publish.ts`, and the cases of `drawn-boards.test.ts`.

use std::collections::BTreeMap;
use std::future::pending;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_common::agent::artifact_publishing::{
    ArtifactPublishing, FlatBoard, PublishCalls, PublishCallsInput, PublishFile, PublishLimits,
};
use kangentic_artifacts::canvas::drawn_boards::{
    DrawnBoard, READ_FRAMES_SCRIPT, ReadBoard, read_board_script, read_boards,
};
use kangentic_artifacts::canvas::flat_board::{BoardSource, FlatBoardInput, flat_board};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::page::live_page::{LivePage, PageFrame, StillPage, StillPages, StillWork};
use kangentic_artifacts::pictures::picture::RgbaPicture;
use kangentic_artifacts::pictures::picture_size::{PictureCrop, PictureSize};
use kangentic_artifacts::pictures::{CaptureOrder, ViewerUrl};
use kangentic_artifacts::publish::build::{PublishBuildInput, PublishBuilder, UnfinishedPage};
use kangentic_artifacts::publish::publisher::is_published_page_link;
use kangentic_artifacts::store::LocalArtifactStore;
use kangentic_shared_types::{LocalArtifact, Number};
use serde_json::{Map, Value, json};
use tokio::time::{Instant, sleep};

use super::support::{MemoryFs, ROOT, load, machine, plain_error};

const NONCE: &str = "abc123";
const SERVED: &str = "http://127.0.0.1:4000/a/token/v1.rabc";

#[test]
fn the_board_scripts_are_the_original_ones() {
    for case in load("board-scripts") {
        case.assert_returns(&[read_board_script(NONCE).as_str(), READ_FRAMES_SCRIPT]);
    }
}

#[test]
fn a_read_board_is_known_by_its_shape() {
    for case in load("drawn-shapes") {
        let value = case.raw_argument(0).unwrap().clone();
        case.assert_returns(&DrawnBoard::read(value).is_some());
    }
}

#[test]
fn a_published_page_is_known_by_its_link() {
    for case in load("published-links") {
        case.assert_returns(&is_published_page_link(&case.argument::<String>(0)));
    }
}

/// `bytes.toString('latin1')`
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| char::from(*byte)).collect()
}

struct Files {
    held: BTreeMap<String, String>,
    reads: Mutex<Vec<String>>,
}

#[async_trait]
impl BoardSource for Files {
    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>> {
        self.reads.lock().unwrap().push(file.to_owned());
        Ok(self.held.get(file).map(|text| text.clone().into_bytes()))
    }
}

fn shown_board(board: FlatBoard) -> Value {
    let files = board
        .files
        .iter()
        .map(|file| (&file.path, latin1(&file.bytes)));
    json!({
        "title": board.title,
        "width": Number::new(board.width),
        "height": Number::new(board.height),
        "rootAttributes": board.root_attributes,
        "bodyAttributes": board.body_attributes,
        "rootFontSize": board.root_font_size,
        "bodyBackground": board.body_background,
        "plainWhite": board.plain_white,
        "css": board.css,
        "html": board.html,
        "files": files.collect::<Vec<_>>(),
    })
}

/// A board of a recording, on top of an empty one.
fn drawn(overrides: &Value) -> Value {
    let mut board = json!({
        "rootAttributes": [], "bodyAttributes": [], "rootFontSize": "16px", "bodyBackground": null,
        "plainWhite": true, "styles": [], "html": "<p>Board</p>", "references": [], "inlineStyles": [],
        "scripts": [], "needsItsPage": false,
    });
    let fields: Map<String, Value> = overrides.as_object().unwrap().clone();
    board.as_object_mut().unwrap().extend(fields);
    board
}

#[tokio::test]
async fn a_board_is_made_flat_as_in_the_original() {
    for case in load("flat-boards") {
        let overrides = case.raw_argument(0).unwrap();
        let board = (!overrides.is_null()).then(|| DrawnBoard::read(drawn(overrides)).unwrap());
        let files = Files {
            held: case.argument(1),
            reads: Mutex::default(),
        };
        let read = ReadBoard {
            address: format!("{SERVED}/boards/1.html"),
            height: 480.0,
            board,
        };
        let input = FlatBoardInput {
            title: "Cart",
            width: 800.0,
            read: &read,
            nonce: NONCE,
            files: &files,
        };
        let flat = flat_board(&input).await.unwrap();
        let reads = files.reads.lock().unwrap().clone();
        case.assert_returns(&json!({ "board": flat.map(shown_board), "reads": reads }));
    }
}

struct Unreadable;

#[async_trait]
impl BoardSource for Unreadable {
    async fn read(&self, _file: &str) -> Result<Option<Vec<u8>>> {
        Err(super::support::plain_error("the host is gone"))
    }
}

/// One that keeps its own page is no failure. One whose file cannot be read is.
#[tokio::test]
async fn a_board_whose_file_cannot_be_read_fails_and_does_not_just_keep_its_page() {
    let sheet = json!({ "styles": [{ "css": null, "href": "page.css", "media": "" }] });
    let read = ReadBoard {
        address: format!("{SERVED}/boards/1.html"),
        height: 480.0,
        board: Some(DrawnBoard::read(drawn(&sheet)).unwrap()),
    };
    let input = FlatBoardInput {
        title: "Cart",
        width: 800.0,
        read: &read,
        nonce: NONCE,
        files: &Unreadable,
    };
    let error = flat_board(&input).await.map(|_| ()).unwrap_err();
    assert_eq!(error.to_string(), "the host is gone");
}

/// What a board's frame does when it is asked.
#[derive(Clone)]
enum Answer {
    Now(Value),
    After(Duration, Value),
    Fails,
    /// The page of the board is stuck in a loop.
    Never,
}

struct BoardFrame {
    url: String,
    answer: Answer,
}

#[async_trait]
impl PageFrame for BoardFrame {
    fn id(&self) -> &str {
        &self.url
    }

    fn url(&self) -> &str {
        &self.url
    }

    async fn evaluate(&self, script: &str) -> Result<Value> {
        if matches!(self.answer, Answer::Never) {
            pending::<()>().await;
        }
        if !script.contains("kng") {
            return Ok(Value::Null);
        }
        match &self.answer {
            Answer::Now(value) => Ok(value.clone()),
            Answer::After(wait, value) => {
                sleep(*wait).await;
                Ok(value.clone())
            }
            Answer::Fails => Err(plain_error("Render frame was disposed")),
            Answer::Never => pending().await,
        }
    }

    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>> {
        if matches!(self.answer, Answer::Never) {
            pending::<()>().await;
        }
        Ok(Vec::new())
    }
}

/// The viewer's own document: it lists the boards, and holds a frame for each that is still there.
struct ViewerFrame {
    state: &'static str,
    boards: Value,
    children: Vec<Arc<dyn PageFrame>>,
}

#[async_trait]
impl PageFrame for ViewerFrame {
    fn id(&self) -> &str {
        "main"
    }

    fn url(&self) -> &str {
        "http://127.0.0.1:4000/viewer/index.html"
    }

    async fn evaluate(&self, script: &str) -> Result<Value> {
        Ok(if script.contains("viewerState") {
            json!(self.state)
        } else {
            self.boards.clone()
        })
    }

    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>> {
        Ok(self.children.clone())
    }
}

#[derive(Clone)]
struct Viewer(Arc<ViewerFrame>);

fn address(number: usize) -> String {
    format!("http://127.0.0.1:4000/a/token/v1/boards/{number}.html")
}

impl Viewer {
    /// Each board's height, and its frame's answer. `None` is a frame that is gone.
    fn of(boards: Vec<(f64, Option<Answer>)>) -> Self {
        let listed = boards.iter().enumerate();
        let listed = listed
            .map(|(index, (height, _))| json!({ "address": address(index + 1), "height": height }));
        let listed = listed.collect();
        let frames = boards
            .into_iter()
            .enumerate()
            .filter_map(|(index, (_, answer))| {
                let url = address(index + 1);
                Some(Arc::new(BoardFrame {
                    url,
                    answer: answer?,
                }) as Arc<dyn PageFrame>)
            });
        Self(Arc::new(ViewerFrame {
            state: "laid-out",
            children: frames.collect(),
            boards: listed,
        }))
    }
}

#[async_trait]
impl LivePage for Viewer {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn url(&self) -> String {
        self.0.url().to_owned()
    }

    async fn title(&self) -> String {
        String::new()
    }

    fn main_frame(&self) -> Arc<dyn PageFrame> {
        self.0.clone()
    }

    async fn capture(&self, _part: Option<PictureCrop>) -> Result<RgbaPicture> {
        Err(plain_error("no picture is taken"))
    }
}

impl StillPage for Viewer {
    fn resize(&self, _size: PictureSize) {}

    fn failed_frames(&self) -> Vec<String> {
        Vec::new()
    }
}

#[async_trait]
impl StillPages for Viewer {
    async fn with_still_page(
        &self,
        _url: &str,
        _size: PictureSize,
        work: StillWork<'_>,
    ) -> Result<()> {
        work(Arc::new(self.clone())).await;
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_board_whose_frame_fails_costs_the_others_nothing() {
    let named = |html: &str| drawn(&json!({ "html": html }));
    let viewer = Viewer::of(vec![
        // It answers last, though it is first.
        (
            300.0,
            Some(Answer::After(Duration::from_millis(60), named("slow"))),
        ),
        (300.0, Some(Answer::Fails)),
        (300.0, Some(Answer::Never)),
        (300.0, Some(Answer::Now(named("fast")))),
        (300.0, None),
        (300.0, Some(Answer::Now(json!({ "html": "not a board" })))),
    ]);
    let boards = read_boards(&viewer, 6, NONCE).await.unwrap().unwrap();
    let addresses: Vec<&str> = boards.iter().map(|read| read.address.as_str()).collect();
    assert_eq!(addresses, (1..=6).map(address).collect::<Vec<_>>());
    let html = boards
        .iter()
        .map(|read| read.board.as_ref().map(|board| board.html.as_str()));
    assert_eq!(
        html.collect::<Vec<_>>(),
        [Some("slow"), None, None, Some("fast"), None, None]
    );
    assert!(
        boards
            .iter()
            .all(|read| (read.height - 300.0).abs() < f64::EPSILON)
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_with_another_number_of_boards_than_the_canvas_is_not_read() {
    let viewer = Viewer::of(vec![(300.0, Some(Answer::Now(drawn(&json!({})))))]);
    assert_eq!(read_boards(&viewer, 2, NONCE).await.unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_does_not_lay_out_its_boards_in_time_is_not_read() {
    let viewer = Viewer(Arc::new(ViewerFrame {
        state: "loading",
        boards: json!([]),
        children: Vec::new(),
    }));
    let started = Instant::now();
    assert_eq!(read_boards(&viewer, 4, NONCE).await.unwrap(), None);
    // 15 s, and half a second for each board.
    assert_eq!(started.elapsed().as_secs(), 17);
}

#[tokio::test(start_paused = true)]
async fn a_board_with_no_height_is_not_laid_out() {
    let board = || Some(Answer::Now(drawn(&json!({}))));
    let viewer = Viewer::of(vec![(300.0, board()), (0.0, board())]);
    assert_eq!(read_boards(&viewer, 2, NONCE).await.unwrap(), None);
}

type Asked = Arc<Mutex<Vec<Value>>>;

/// The host of the recordings.
struct Host {
    has_canvas: bool,
    limit: u64,
    asked: Asked,
}

impl ArtifactPublishing for Host {
    fn tool(&self) -> &'static str {
        "Artifact"
    }

    fn limits(&self) -> PublishLimits {
        PublishLimits {
            file_bytes: self.limit,
        }
    }

    fn has_canvas(&self) -> bool {
        self.has_canvas
    }

    fn canvas_files(&self, title: &str, boards: &[FlatBoard]) -> Option<Vec<PublishFile>> {
        if boards.iter().any(|board| board.height > 8000.0) {
            return None;
        }
        let titles = std::iter::once(title).chain(boards.iter().map(|board| board.title.as_str()));
        let manifest = PublishFile {
            path: "project/canvas.json".to_owned(),
            bytes: titles.collect::<Vec<_>>().join("|").into_bytes(),
        };
        let drawn = boards.iter().enumerate().map(|(index, board)| PublishFile {
            path: format!("project/{index}.html"),
            bytes: board.html.clone().into_bytes(),
        });
        Some(std::iter::once(manifest).chain(drawn).collect())
    }

    fn calls(&self, input: &PublishCallsInput) -> PublishCalls {
        let files = input.files.iter();
        let files = files.map(|file| json!({ "path": file.path, "bytes": file.bytes }));
        let previous = input.previous.as_ref();
        let previous =
            previous.map(|page| json!({ "url": page.url, "removedFiles": page.removed_files }));
        let call = json!({
            "form": input.form, "folder": input.folder, "title": input.title,
            "files": files.collect::<Vec<_>>(), "previous": previous,
        });
        self.asked.lock().unwrap().push(json!(["calls", call]));
        PublishCalls {
            lines: Vec::new(),
            results_to_update: 1,
            results_to_create: 2,
        }
    }
}

const TASK: &str = "e6c16486-2e84-4348-85f6-a36480245a20";
const ARTIFACT: &str = "art000000001";

fn artifact_of(input: &Value) -> LocalArtifact {
    let saved_at = "2026-01-01T00:00:00.000Z";
    let mut artifact = json!({
        "id": ARTIFACT, "taskId": TASK, "name": "Checkout & \"co\"", "kind": input["kind"],
        "original": input["original"],
        "versions": [
            { "number": 1, "savedAt": "", "bytes": 1 },
            { "number": 2, "savedAt": saved_at, "bytes": 1 },
        ],
        "nextVersion": 3, "createdAt": saved_at, "updatedAt": saved_at,
    });
    if let Some(given) = input["published"].as_object() {
        let mut published = json!({
            "url": "https://claude.ai/artifact/Canvas1", "version": 1, "publishedAt": saved_at,
        });
        published.as_object_mut().unwrap().extend(given.clone());
        artifact["published"] = published;
    }
    serde_json::from_value(artifact).unwrap()
}

/// The page of the recording: its boards, or one that laid out another number of them.
fn viewer_of(input: &Value) -> Viewer {
    let boards = match input.get("boards") {
        Some(Value::Null) => vec![(1.0, None); 9],
        boards => boards
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|board| {
                (
                    board["height"].as_f64().unwrap(),
                    Some(Answer::Now(board["board"].clone())),
                )
            })
            .collect(),
    };
    Viewer::of(boards)
}

#[tokio::test(start_paused = true)]
async fn a_publish_is_written_as_in_the_original() {
    for case in load("newer/publish-builds") {
        let input = case.raw_argument(0).unwrap();
        let memory = Arc::new(MemoryFs::default());
        for (file, text) in input["files"].as_object().unwrap() {
            memory.put(
                &format!("{ROOT}/{TASK}/{ARTIFACT}/v2/{file}"),
                text.as_str().unwrap(),
            );
        }
        let drawings = MemoryFs::default();
        drawings.put(
            &format!("{ROOT}/{TASK}-publish/{ARTIFACT}-v1/old.html"),
            "old",
        );
        drawings.put(&format!("{ROOT}/{TASK}/draft.html"), "draft");
        let asked = Asked::default();
        let host = Host {
            has_canvas: input["hasCanvas"] != false,
            limit: input["limit"].as_u64().unwrap_or(1_000_000),
            asked: asked.clone(),
        };
        let unfinished = input.get("unfinished").map(|page| UnfinishedPage {
            url: page["url"].as_str().unwrap().to_owned(),
            form: serde_json::from_value(page["form"].clone()).unwrap(),
            files: serde_json::from_value(page["files"].clone()).unwrap(),
        });
        let queries = asked.clone();
        let viewer_url: ViewerUrl = Arc::new(move |query: &[(&str, &str)]| {
            queries.lock().unwrap().push(json!(["query", query]));
            "http://127.0.0.1:4000/viewer/index.html".to_owned()
        });
        let pages = Arc::new(viewer_of(input));
        let builder = PublishBuilder::new(pages, Arc::new(CaptureOrder::default()), machine());
        let store = LocalArtifactStore::new(memory, Arc::default(), machine());
        let artifact = artifact_of(input);
        let request = PublishBuildInput {
            artifact: &artifact,
            version: Number::from(2),
            store: &store,
            publishing: &host,
            drawings: &drawings,
            unfinished: unfinished.as_ref(),
        };
        let outcome = match builder.build(&request, async { Ok(viewer_url) }).await {
            Ok(built) => {
                json!({ "form": built.form, "files": built.files, "previousUrl": built.previous_url })
            }
            Err(error) => json!({ "refused": error.to_string() }),
        };
        let asked = asked.lock().unwrap().clone();
        case.assert_returns(
            &json!({ "outcome": outcome, "asked": asked, "drawings": drawings.tree() }),
        );
    }
}
