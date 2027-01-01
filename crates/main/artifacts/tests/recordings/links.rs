//! What a link, a file, a canvas of claude.ai or an agent's own page becomes. The timed cases are those of
//! `artifact-originals.test.ts`, `claude-canvas-original.test.ts` and `pane-original.test.ts`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_app_traits::PartError;
use kangentic_artifacts::artifacts::domain_report::MessageReports;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::originals::brought::{
    FileTransfer, OriginalInput, link_board_manifest, original_from_file, original_from_path,
};
use kangentic_artifacts::originals::claude::{
    ClaudeLayoutAssumption, ClaudeLayoutReports, HOLDS_ANOTHER_FRAME_SCRIPT,
    HOLDS_ONLY_A_FRAME_SCRIPT, claude_artifact_name,
};
use kangentic_artifacts::originals::claude_canvas::{
    BoardPages, ClaudeBoard, CopiedCanvas, MarkedBoard, READ_FRAME_SCRIPT, READ_LIST_SCRIPT,
    READ_MARKUP_SCRIPT, board_addresses, board_slug, canvas_board_list, canvas_original_files,
    original_from_claude_canvas,
};
use kangentic_artifacts::originals::link::{
    FRAME_ADDRESSES_SCRIPT, LinkOriginal, LinkOriginals, LinkRequest, PAGE_ANSWER_SCRIPT,
    PageJudgement, figma_original, is_claude_content_host, judge_page, link_kind,
};
use kangentic_artifacts::originals::pane::{
    CAPTURE_OPENED_PAGE_NOTE, CallerBrowser, PaneAnswer, kit_from_pane, original_from_pane,
};
use kangentic_artifacts::page::live_link_guests::LiveLinkGuests;
use kangentic_artifacts::page::live_page::{
    LivePage, PageFiles, PageFrame, SnapshotPage, SnapshotPages, SnapshotRequest, SnapshotWork,
};
use kangentic_artifacts::pictures::PicturePngs;
use kangentic_artifacts::pictures::picture::RgbaPicture;
use kangentic_artifacts::pictures::picture_size::PictureCrop;
use kangentic_artifacts::store::{ArtifactFileInput, FileContent};
use kangentic_browser_sessions::drive::pane_driver::DriveRefusal;
use kangentic_remote_hosts::disk::Disk;
use kangentic_shared_domain::browser::design_agent_browser_owner;
use kangentic_shared_types::{LocalArtifactOriginalKind, Number};
use serde_json::{Value, json};
use tokio::time::Instant;
use url::Url;

use super::converted::pictures;
use super::pages::Site;
use super::source::{NoReports, conversions};
use super::support::{load, plain_error};

/// A long file by its length.
fn shown_files(files: &[ArtifactFileInput]) -> Vec<Value> {
    let shown = files.iter().map(|file| match &file.content {
        FileContent::Bytes(bytes) => {
            let text = String::from_utf8_lossy(bytes);
            let length = text.encode_utf16().count();
            if length > 20_000 {
                json!([file.path, length])
            } else {
                json!([file.path, text])
            }
        }
        FileContent::CopyFrom(source) => {
            json!([file.path, { "place": source.place, "path": source.path, "size": source.size }])
        }
    });
    shown.collect()
}

fn shown_original(original: &OriginalInput) -> Value {
    let mut shown = json!({ "name": original.name, "kind": original.kind });
    if let Some(url) = &original.url {
        shown["url"] = json!(url);
    }
    shown["files"] = json!(shown_files(&original.files));
    if let Some(readable) = &original.readable {
        shown["readable"] = json!(readable);
    }
    for (name, is_set) in [
        ("captured", original.captured),
        ("provisional", original.provisional),
    ] {
        if is_set {
            shown[name] = json!(true);
        }
    }
    shown
}

fn outcome(result: Result<Value>) -> Value {
    match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({
            "refused": matches!(error, PartError::Refused(_)), "error": error.to_string(),
        }),
    }
}

#[test]
fn links_are_sorted_as_in_the_original() {
    for case in load("link-kinds") {
        let kind = link_kind(&case.argument::<String>(0));
        case.assert_returns(&outcome(
            kind.map(|(url, kind)| json!({ "url": url.as_str(), "kind": kind })),
        ));
    }
    for case in load("claude-hosts") {
        case.assert_returns(&is_claude_content_host(&case.argument::<String>(0)));
    }
    for case in load("claude-names") {
        let (page_title, tab_title): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&claude_artifact_name(&page_title, &tab_title));
    }
}

#[test]
fn a_figma_link_becomes_the_page_the_original_writes() {
    for case in load("link-manifests") {
        let manifest = link_board_manifest(&case.argument::<String>(0), case.argument(1)).unwrap();
        // Half a character has no place in a Rust text, so a title cut inside one ends in another mark.
        let shown = json!(shown_files(&[manifest]))
            .to_string()
            .replace('\u{fffd}', r"\\ud83c");
        case.assert_returns(&serde_json::from_str::<Value>(&shown).unwrap());
    }
    for case in load("figma-originals") {
        let url = Url::parse(&case.argument::<String>(0)).unwrap();
        let picture = case.argument::<String>(1);
        let picture = (!picture.is_empty()).then(|| picture.into_bytes());
        let original = figma_original(&url, picture, &case.argument::<String>(2)).unwrap();
        case.assert_returns(&shown_original(&original));
    }
}

#[test]
fn the_boards_of_a_canvas_are_those_of_the_original() {
    for case in load("claude-board-lists") {
        let marked: Vec<MarkedBoard> = case.argument(1);
        case.assert_returns(&canvas_board_list(case.raw_argument(0).unwrap(), &marked));
    }
    for case in load("claude-board-slugs") {
        case.assert_returns(&board_slug(&case.argument::<String>(0)));
    }
    for case in load("claude-board-addresses") {
        let files: Vec<String> = case.argument(0);
        let boards: Vec<ClaudeBoard> = files.iter().map(|file| board(file)).collect();
        case.assert_returns(&board_addresses(&boards).into_iter().collect::<Vec<_>>());
    }
    for case in load("claude-canvas-files") {
        let boards: Vec<ClaudeBoard> = case.argument(0);
        let read: Vec<(String, Value)> = case.argument(1);
        let read = read.into_iter().map(|(name, page)| {
            let long = |length| "a".repeat(usize::try_from(length).unwrap());
            let page = page
                .as_u64()
                .map(long)
                .or_else(|| page.as_str().map(str::to_owned));
            (name, page)
        });
        let read: BoardPages = read.collect();
        case.assert_result(
            &canvas_original_files(&boards, &read, case.argument(2))
                .map(|files| shown_files(&files)),
        );
    }
}

/// The list a canvas of claude.ai really had, from the original's own test.
#[test]
fn a_real_list_of_boards_keeps_its_order_titles_and_sizes() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/claude-canvas-project.json"
    );
    let project: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let boards = canvas_board_list(&project, &[]);
    let boards = boards
        .iter()
        .map(|board| json!([board.title, board.width, board.height]));
    assert_eq!(
        boards.collect::<Value>(),
        json!([
            ["Overview", 1700, 560],
            ["First option", 1700, 3410],
            ["Second option", 1700, 3500],
            ["Third option", 1700, 2000]
        ])
    );
}

#[tokio::test]
async fn a_brought_file_becomes_what_the_original_makes() {
    let conversions = conversions(Platform::Linux);
    for case in load("brought-files") {
        let text = |index| case.raw_argument(index).and_then(Value::as_str);
        let original = original_from_file(&conversions, text(0), text(1)).await;
        case.assert_returns(&outcome(original.map(|original| shown_original(&original))));
    }
}

/// The recording's `/in` folder, made for real under the temp folder.
#[tokio::test]
async fn a_brought_path_becomes_what_the_original_makes() {
    let conversions = conversions(Platform::current());
    let disk: Arc<dyn Disk> = Arc::new(SystemFiles);
    for case in load("brought-paths") {
        let folder = tempfile::tempdir().unwrap();
        let inside = folder.path().join("in");
        std::fs::create_dir(&inside).unwrap();
        for (path, text) in case.files() {
            std::fs::write(inside.join(path.strip_prefix("/in/").unwrap()), text).unwrap();
        }
        let root = inside.to_string_lossy().into_owned();
        let asked = case.raw_argument(1).and_then(Value::as_str);
        let asked = asked.map(|path| match path.strip_prefix("/in") {
            Some("") => root.clone(),
            Some(name) => inside.join(&name[1..]).to_string_lossy().into_owned(),
            None => path.to_owned(),
        });
        let name = case.raw_argument(0).and_then(Value::as_str);
        let transfer = FileTransfer::default();
        let original =
            original_from_path(&conversions, &disk, name, asked.as_deref(), transfer).await;
        let shown = outcome(original.map(|original| shown_original(&original))).to_string();
        let real = |name: &str| Value::from(inside.join(name).to_string_lossy()).to_string();
        let shown = shown.replace(&real("a.txt"), "\"/in/a.txt\"");
        let shown = shown.replace(&real("page.html"), "\"/in/page.html\"");
        case.assert_returns(&serde_json::from_str::<Value>(&shown).unwrap());
    }
}

/// What a frame says to a script.
enum Say {
    Value(Value),
    Fails,
    Hangs,
}

type Says = Box<dyn Fn(&str) -> Say + Send + Sync>;
type Below = Box<dyn Fn() -> Held + Send + Sync>;

/// What a frame answers when it is asked for the frames in it.
enum Held {
    Frames(Vec<Arc<dyn PageFrame>>),
    Fails,
    Hangs,
}

struct Frame {
    id: String,
    url: String,
    says: Says,
    below: Below,
}

impl Frame {
    fn new(url: &str, says: impl Fn(&str) -> Say + Send + Sync + 'static) -> Self {
        Self {
            id: url.to_owned(),
            url: url.to_owned(),
            says: Box::new(says),
            below: Box::new(|| Held::Frames(Vec::new())),
        }
    }

    fn holding(self, frames: Vec<Arc<dyn PageFrame>>) -> Self {
        Self {
            below: Box::new(move || Held::Frames(frames.clone())),
            ..self
        }
    }
}

#[async_trait]
impl PageFrame for Frame {
    fn id(&self) -> &str {
        &self.id
    }

    fn url(&self) -> &str {
        &self.url
    }

    async fn evaluate(&self, script: &str) -> Result<Value> {
        match (self.says)(script) {
            Say::Value(value) => Ok(value),
            Say::Fails => Err(plain_error("frame gone")),
            Say::Hangs => std::future::pending().await,
        }
    }

    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>> {
        match (self.below)() {
            Held::Frames(frames) => Ok(frames),
            Held::Fails => Err(plain_error("page is loading")),
            Held::Hangs => std::future::pending().await,
        }
    }
}

struct Page {
    main: Arc<dyn PageFrame>,
    title: String,
    picture: (u32, u32),
    destroyed: Arc<AtomicBool>,
}

impl Page {
    fn new(main: Arc<dyn PageFrame>, title: &str) -> Self {
        Self {
            main,
            title: title.to_owned(),
            picture: (1, 1),
            destroyed: Arc::default(),
        }
    }
}

#[async_trait]
impl LivePage for Page {
    fn is_destroyed(&self) -> bool {
        self.destroyed.load(Ordering::SeqCst)
    }

    fn url(&self) -> String {
        self.main.url().to_owned()
    }

    async fn title(&self) -> String {
        self.title.clone()
    }

    fn main_frame(&self) -> Arc<dyn PageFrame> {
        self.main.clone()
    }

    async fn capture(&self, _part: Option<PictureCrop>) -> Result<RgbaPicture> {
        let (width, height) = self.picture;
        let pixels = usize::try_from(width * height).unwrap();
        Ok(RgbaPicture {
            width,
            height,
            rgba: vec![255; pixels * 4],
        })
    }
}

impl SnapshotPage for Page {
    fn files(&self) -> Arc<dyn PageFiles> {
        Arc::new(Site::of(""))
    }
}

struct OnePage(Arc<Page>);

#[async_trait]
impl SnapshotPages for OnePage {
    async fn with_snapshot_page(
        &self,
        _request: SnapshotRequest,
        work: SnapshotWork<'_>,
    ) -> Result<()> {
        work(self.0.clone()).await;
        Ok(())
    }
}

/// What was reported, after checking that nothing but the fixed words left.
#[derive(Default)]
struct Reports {
    sent: Mutex<Vec<String>>,
    refuse_first: AtomicBool,
}

impl MessageReports for Reports {
    fn is_active(&self) -> bool {
        true
    }

    fn report_message(&self, message: &str, tags: Tags, fingerprint: Vec<String>) -> bool {
        assert_eq!(
            message,
            "claude.ai artifact page was not laid out as expected"
        );
        let part = tags["layout_assumption"].clone();
        assert_eq!(tags.len(), 1);
        assert_eq!(
            fingerprint,
            ["claude-artifact-layout".to_owned(), part.clone()]
        );
        self.sent.lock().unwrap().push(part);
        !self.refuse_first.swap(false, Ordering::SeqCst)
    }
}

impl Reports {
    fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }
}

#[test]
fn a_part_counts_as_sent_only_once_a_report_went() {
    let reports = Arc::new(Reports::default());
    reports.refuse_first.store(true, Ordering::SeqCst);
    let layout = ClaudeLayoutReports::new(reports.clone());
    for _ in 0..3 {
        layout.report(ClaudeLayoutAssumption::NoBoardRead);
    }
    assert_eq!(reports.sent(), ["no_board_read", "no_board_read"]);
}

fn saved_page(html: &str, title: &str) -> Value {
    json!({
        "html": html, "images": [], "styles": [], "attributeStyles": [], "base": "https://example.com/",
        "loaded": [], "fontRanges": [], "title": title, "width": 1280,
    })
}

fn is_serializer(script: &str) -> bool {
    script.contains("importNode")
}

/// Answers as a page that opened, and is no canvas.
fn plain_page(html: &str, title: &str, script: &str) -> Say {
    Say::Value(if is_serializer(script) {
        saved_page(html, title)
    } else if script == HOLDS_ONLY_A_FRAME_SCRIPT || script == HOLDS_ANOTHER_FRAME_SCRIPT {
        json!(false)
    } else if script == READ_LIST_SCRIPT {
        Value::Null
    } else {
        json!([])
    })
}

struct Copier {
    originals: LinkOriginals,
    reports: Arc<Reports>,
}

fn copier(page: Page) -> Copier {
    let reports = Arc::new(Reports::default());
    let pngs = PicturePngs::new(Arc::new(pictures("good")), Arc::new(NoReports));
    Copier {
        originals: LinkOriginals::new(
            Arc::new(OnePage(Arc::new(page))),
            pngs,
            ClaudeLayoutReports::new(reports.clone()),
        ),
        reports,
    }
}

impl Copier {
    async fn copy(&self, url: &str, kind: LocalArtifactOriginalKind) -> LinkOriginal {
        let link = LinkRequest {
            project_id: "p".to_owned(),
            task_id: "t".to_owned(),
            url: Url::parse(url).unwrap(),
            kind,
        };
        self.originals.original_from_link(&link).await.unwrap()
    }
}

fn name_of(copy: &LinkOriginal) -> &'static str {
    match copy {
        LinkOriginal::Unopened => "unopened",
        LinkOriginal::Opened(original) if original.provisional => "provisional",
        LinkOriginal::Opened(_) => "opened",
    }
}

fn opened(copy: LinkOriginal) -> OriginalInput {
    let original = match copy {
        LinkOriginal::Opened(original) => Some(original),
        LinkOriginal::Unopened => None,
    };
    original.unwrap()
}

fn text_of(files: &[ArtifactFileInput], path: &str) -> String {
    let file = files.iter().find(|file| file.path == path).unwrap();
    let bytes = match &file.content {
        FileContent::Bytes(bytes) => Some(bytes.clone()),
        FileContent::CopyFrom(_) => None,
    };
    String::from_utf8(bytes.unwrap()).unwrap()
}

#[tokio::test]
async fn a_page_is_judged_as_in_the_original() {
    for case in load("judged-pages") {
        let answer = case.raw_argument(1).unwrap().clone();
        let main = Frame::new("main", move |script| {
            assert_eq!(script, PAGE_ANSWER_SCRIPT);
            if answer.get("throws").is_some() {
                Say::Fails
            } else {
                Say::Value(answer.clone())
            }
        });
        let link = Url::parse(&case.argument::<String>(0)).unwrap();
        let judged = judge_page(&Page::new(Arc::new(main), ""), &link).await;
        case.assert_returns(&match judged {
            PageJudgement::Opened => "opened",
            PageJudgement::Unsure => "unsure",
            PageJudgement::Unopened => "unopened",
        });
    }
}

const FIGMA: &str = "https://www.figma.com/design/abc/Home";

/// Figma's page says `later` once it has been up for 3 s.
fn figma_page(first: Value, later: Value, picture: (u32, u32)) -> Page {
    let opened = Instant::now();
    let main = Frame::new(FIGMA, move |_| {
        let is_late = opened.elapsed().as_secs() >= 3;
        Say::Value(if is_late {
            later.clone()
        } else {
            first.clone()
        })
    });
    Page {
        picture,
        ..Page::new(Arc::new(main), "Home")
    }
}

#[tokio::test(start_paused = true)]
async fn a_figma_link_that_did_not_open_is_told_from_one_that_did() {
    let page = |status: u32, asks: bool| json!({ "address": FIGMA, "status": status, "asksForPassword": asks });
    let sign_in = json!({
        "address": "https://login.example.com/?next=https%3A%2F%2Fwww.figma.com%2Fdesign%2Fabc%2FHome",
        "status": 200, "asksForPassword": false,
    });
    for (first, later, picture, expected, shortest_ms) in [
        (page(200, false), page(200, false), (1, 1), "opened", 6_000),
        (
            page(200, false),
            page(200, false),
            (0, 0),
            "provisional",
            6_000,
        ),
        (sign_in.clone(), sign_in.clone(), (1, 1), "unopened", 1_500),
        (
            page(200, true),
            page(200, true),
            (1, 1),
            "provisional",
            6_000,
        ),
        // Figma sends to its sign-in only once its own scripts run.
        (page(200, false), sign_in, (1, 1), "unopened", 6_000),
        (
            page(404, false),
            page(404, false),
            (1, 1),
            "unopened",
            1_500,
        ),
    ] {
        let copier = copier(figma_page(first, later, picture));
        let started = Instant::now();
        let copy = copier.copy(FIGMA, LocalArtifactOriginalKind::Figma).await;
        assert_eq!(name_of(&copy), expected);
        // The picture is made on a real thread, and the paused clock runs on while it works.
        let is_drawn = shortest_ms == 6_000;
        let elapsed = started.elapsed().as_millis();
        assert!(elapsed == shortest_ms || (is_drawn && elapsed > shortest_ms));
        if let LinkOriginal::Opened(original) = copy {
            let has_picture = original.files.iter().any(|file| file.path == "figma.png");
            assert_eq!(has_picture, picture != (0, 0));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_link_that_did_not_open_is_told_from_one_that_did() {
    let report = "https://example.com/report";
    let front = "https://example.com/";
    let web = LocalArtifactOriginalKind::Web;
    for (link, kind, change, expected) in [
        (report, web, json!({}), "opened"),
        (report, web, json!({ "status": 404 }), "unopened"),
        (
            report,
            web,
            json!({ "asksForPassword": true }),
            "provisional",
        ),
        (
            report,
            LocalArtifactOriginalKind::Claude,
            json!({}),
            "unopened",
        ),
        (
            front,
            web,
            json!({ "address": "https://example.com/home", "asksForPassword": true }),
            "provisional",
        ),
    ] {
        let mut answer = json!({ "address": link, "status": 200, "asksForPassword": false });
        for (name, value) in change.as_object().unwrap() {
            answer[name] = value.clone();
        }
        let main = Frame::new(link, move |script| {
            if script == PAGE_ANSWER_SCRIPT {
                return Say::Value(answer.clone());
            }
            plain_page("<p>page</p>", "Page", script)
        });
        let copy = copier(Page::new(Arc::new(main), "")).copy(link, kind).await;
        assert_eq!(name_of(&copy), expected, "{link} {change}");
    }
}

const ARTIFACT: &str = "https://claude.ai/public/artifacts/x";
const CONTENT: &str = "https://abc.claudeusercontent.com/";
const CLAUDE: LocalArtifactOriginalKind = LocalArtifactOriginalKind::Claude;

/// claude.ai's page around one content frame.
fn shell(content: Arc<dyn PageFrame>, tab_title: &str) -> Page {
    let main = Frame::new(ARTIFACT, |script| {
        plain_page("The toolbar", "The toolbar", script)
    });
    Page::new(Arc::new(main.holding(vec![content])), tab_title)
}

#[tokio::test(start_paused = true)]
async fn the_artifact_inside_the_page_of_claude_ai_is_copied_and_named() {
    let inner = |title: &'static str| {
        Arc::new(Frame::new("about:srcdoc", move |script| {
            plain_page("<h1>Sums</h1>", title, script)
        })) as Arc<dyn PageFrame>
    };
    for (html, holds_only_a_frame, title, expected) in [
        ("", true, "Sums", ["Sums", "<h1>Sums</h1>"]),
        ("", true, "", ["Unit prices", "<h1>Sums</h1>"]),
        // A React one draws in the page itself, whatever it embeds.
        (
            "<h1>App</h1>",
            false,
            "Sums",
            ["Unit prices", "<h1>App</h1>"],
        ),
    ] {
        let content = Frame::new(CONTENT, move |script| {
            if script == HOLDS_ONLY_A_FRAME_SCRIPT {
                return Say::Value(json!(holds_only_a_frame));
            }
            plain_page(html, "Claude User Content", script)
        });
        let page = shell(
            Arc::new(content.holding(vec![inner(title)])),
            "Unit prices - Claude",
        );
        let original = opened(copier(page).copy(ARTIFACT, CLAUDE).await);
        assert_eq!(
            [
                original.name.as_str(),
                &text_of(&original.files, "index.html")
            ],
            expected
        );
        assert_eq!(original.url.as_deref(), Some(ARTIFACT));
        assert_eq!(original.files.len(), 2);
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_layout_of_the_page_is_reported_once_and_copied_all_the_same() {
    type Holds = fn() -> Say;
    let cases: [(Holds, LocalArtifactOriginalKind, &[&str]); 5] = [
        (|| Say::Value(json!(true)), CLAUDE, &["shell_layout"]),
        (|| Say::Value(json!(false)), CLAUDE, &[]),
        (|| Say::Hangs, CLAUDE, &[]),
        (|| Say::Fails, CLAUDE, &[]),
        (
            || Say::Value(json!(true)),
            LocalArtifactOriginalKind::Web,
            &[],
        ),
    ];
    for (holds_another, kind, expected) in cases {
        let answers = move |script: &str| {
            if script == HOLDS_ANOTHER_FRAME_SCRIPT {
                return holds_another();
            }
            plain_page("<h1>Zebra secret</h1>", "Zebra secret", script)
        };
        let main =
            Frame::new(ARTIFACT, answers).holding(vec![Arc::new(Frame::new(CONTENT, answers))]);
        let copier = copier(Page::new(Arc::new(main), ""));
        for _ in 0..2 {
            assert_eq!(
                opened(copier.copy(ARTIFACT, kind).await).name,
                "Zebra secret"
            );
        }
        assert_eq!(copier.reports.sent(), expected);
    }
}

const WARM_UP: &str = "https://abc.claudeusercontent.com/_warmup";

/// A page of claude.ai whose frames are what `frames_at` gives for the time since it loaded. `None` is a page
/// that does not answer.
fn loading(frames_at: fn(u128) -> Option<Vec<&'static str>>) -> Page {
    let opened = Instant::now();
    let now = move || frames_at(opened.elapsed().as_millis());
    let main = Frame::new(ARTIFACT, move |script| {
        if script == FRAME_ADDRESSES_SCRIPT {
            return now().map_or(Say::Fails, |addresses| Say::Value(json!(addresses)));
        }
        plain_page("<h1>Around it</h1>", "Around it", script)
    });
    let below: Below = Box::new(move || {
        let frame = |address: &str| {
            let title = if address == WARM_UP {
                "Blank"
            } else {
                "Pricing table"
            };
            Arc::new(Frame::new(address, move |script| {
                plain_page("<h1>x</h1>", title, script)
            })) as Arc<dyn PageFrame>
        };
        now().map_or(Held::Fails, |addresses| {
            Held::Frames(addresses.into_iter().map(frame).collect())
        })
    });
    Page::new(Arc::new(Frame { below, ..main }), "")
}

#[tokio::test(start_paused = true)]
async fn a_page_of_claude_ai_is_waited_for_while_it_loads() {
    let copier = copier(loading(|elapsed| {
        Some(vec![if elapsed < 7_000 { WARM_UP } else { CONTENT }])
    }));
    assert_eq!(
        opened(copier.copy(ARTIFACT, CLAUDE).await).name,
        "Pricing table"
    );
    assert!(copier.reports.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_page_of_claude_ai_that_loads_again_is_looked_at_again() {
    let copier = copier(loading(|elapsed| match elapsed {
        0..500 => Some(vec![WARM_UP]),
        500..2_000 => None,
        _ => Some(vec![CONTENT]),
    }));
    assert_eq!(
        opened(copier.copy(ARTIFACT, CLAUDE).await).name,
        "Pricing table"
    );
    assert!(copier.reports.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_page_with_nothing_on_the_way_is_known_not_to_open_in_4_seconds() {
    let copier = copier(loading(|elapsed| {
        Some(if elapsed < 600 { vec![WARM_UP] } else { vec![] })
    }));
    let started = Instant::now();
    assert_eq!(name_of(&copier.copy(ARTIFACT, CLAUDE).await), "unopened");
    assert!(started.elapsed().as_millis() <= 4_000);
    assert!(copier.reports.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_page_that_never_gets_past_warming_up_does_not_open() {
    let copier = copier(loading(|_| Some(vec![WARM_UP])));
    for _ in 0..2 {
        assert_eq!(name_of(&copier.copy(ARTIFACT, CLAUDE).await), "unopened");
    }
    assert_eq!(copier.reports.sent(), ["content_frame_timeout"]);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_never_answers_or_is_closed_is_not_reported() {
    let closed = loading(|_| Some(vec![WARM_UP]));
    closed.destroyed.store(true, Ordering::SeqCst);
    for page in [loading(|_| None), closed] {
        let copier = copier(page);
        assert_eq!(name_of(&copier.copy(ARTIFACT, CLAUDE).await), "unopened");
        assert!(copier.reports.sent().is_empty());
    }
}

fn board(file: &str) -> ClaudeBoard {
    ClaudeBoard {
        file: file.to_owned(),
        title: file.to_owned(),
        width: Number::new(800.0),
        height: Some(Number::new(600.0)),
    }
}

/// A canvas of claude.ai: its list, the boards on it, and the frames that are up or that an address brings up.
#[derive(Default)]
struct Canvas {
    list: Value,
    marked: Vec<&'static str>,
    mounted: Vec<Arc<dyn PageFrame>>,
    by_address: Vec<(&'static str, Arc<dyn PageFrame>)>,
    destroyed: Arc<AtomicBool>,
    gone_when_marked: bool,
    /// How long the content lists no frames, because a board in it is stuck.
    stuck_for: Duration,
}

struct Read {
    result: Result<Option<CopiedCanvas>>,
    addresses: Vec<String>,
    reports: Vec<String>,
    elapsed_ms: u128,
}

impl Read {
    fn files(self) -> Vec<ArtifactFileInput> {
        self.result.unwrap().unwrap().files
    }

    fn refusal(&self) -> String {
        let message = match &self.result {
            Err(PartError::Refused(message)) => Some(message.clone()),
            _ => None,
        };
        message.unwrap()
    }
}

impl Canvas {
    fn with(marked: &[&'static str], mounted: Vec<Arc<dyn PageFrame>>) -> Self {
        Self {
            marked: marked.to_vec(),
            mounted,
            ..Self::default()
        }
    }

    async fn read(self) -> Read {
        let frames = Arc::new(Mutex::new(self.mounted));
        let addresses = Arc::new(Mutex::new(Vec::new()));
        let marks: Value = self
            .marked
            .iter()
            .map(|file| json!({ "file": file, "title": "", "width": 800, "height": 600 }))
            .collect();
        let (list, gone, destroyed) = (
            self.list,
            self.gone_when_marked,
            Arc::clone(&self.destroyed),
        );
        let content = Frame::new(CONTENT, move |script| {
            if script == READ_LIST_SCRIPT {
                return Say::Value(list.clone());
            }
            assert_eq!(script, READ_MARKUP_SCRIPT);
            destroyed.fetch_or(gone, Ordering::SeqCst);
            Say::Value(marks.clone())
        });
        let shown = Arc::clone(&frames);
        let (opened, stuck_for) = (Instant::now(), self.stuck_for);
        let below: Below = Box::new(move || {
            if opened.elapsed() < stuck_for {
                return Held::Hangs;
            }
            Held::Frames(shown.lock().unwrap().clone())
        });
        let content: Arc<dyn PageFrame> = Arc::new(Frame { below, ..content });
        let (asked, by_address) = (Arc::clone(&addresses), self.by_address);
        let main = Frame::new(ARTIFACT, move |script| {
            let address = script
                .strip_prefix("location.hash = \"")
                .unwrap()
                .strip_suffix('"')
                .unwrap();
            asked.lock().unwrap().push(address.to_owned());
            if let Some((_, frame)) = by_address.iter().find(|(known, _)| *known == address) {
                frames.lock().unwrap().push(Arc::clone(frame));
            }
            Say::Value(Value::Null)
        });
        let page = Page {
            destroyed: self.destroyed,
            ..Page::new(Arc::new(main), "")
        };
        let reports = Arc::new(Reports::default());
        let started = Instant::now();
        let layout = ClaudeLayoutReports::new(reports.clone());
        let result = original_from_claude_canvas(&page, &content, &layout).await;
        let addresses = addresses.lock().unwrap().clone();
        Read {
            result,
            addresses,
            reports: reports.sent(),
            elapsed_ms: started.elapsed().as_millis(),
        }
    }
}

fn board_frame(
    file: &'static str,
    read: impl Fn() -> Say + Send + Sync + 'static,
) -> Arc<dyn PageFrame> {
    Arc::new(Frame::new(file, move |script| {
        if is_serializer(script) {
            return read();
        }
        assert_eq!(script, READ_FRAME_SCRIPT);
        Say::Value(json!({ "file": file, "drawn": true }))
    }))
}

fn drawn(file: &'static str) -> Arc<dyn PageFrame> {
    board_frame(file, move || {
        Say::Value(saved_page(&format!("<body><h1>{file}</h1></body>"), ""))
    })
}

fn board_titles(files: &[ArtifactFileInput]) -> Vec<String> {
    let manifest: Value = serde_json::from_str(&text_of(files, "canvas.json")).unwrap();
    let boards = manifest["boards"].as_array().unwrap().iter();
    boards
        .map(|board| board["title"].as_str().unwrap().to_owned())
        .collect()
}

const NOT_COPIED: &str = "This board could not be copied";

#[tokio::test(start_paused = true)]
async fn every_board_is_copied_and_one_that_is_not_up_is_asked_for() {
    let no_board = Arc::new(Frame::new("other", |_| Say::Value(Value::Null)));
    let read = Canvas {
        list: json!({
            "title": "Checkout", "pages": [{ "id": "one" }, { "id": "two" }],
            "order": ["Main.dc.html", "Other Page.dc.html"],
            "boards": { "Main.dc.html": { "w": 800, "h": 600 }, "Other Page.dc.html": { "w": 500, "h": 400, "page": "two" } },
        }),
        by_address: vec![("#artboard-other-page", drawn("Other Page.dc.html"))],
        ..Canvas::with(&["Main.dc.html"], vec![no_board, drawn("Main.dc.html")])
    };
    let read = read.read().await;
    assert_eq!(read.addresses, ["#artboard-other-page"]);
    assert!(read.reports.is_empty());
    let canvas = read.result.unwrap().unwrap();
    assert_eq!(canvas.title.as_deref(), Some("Checkout"));
    let first = text_of(&canvas.files, "index.html");
    assert!(first.contains("<h1>Main.dc.html</h1>"));
    // A board may fill its frame, so its copy is held to the height claude.ai gives it.
    assert!(first.contains("html{height:600px!important}"));
    assert!(text_of(&canvas.files, "board-02.html").contains("<h1>Other Page.dc.html</h1>"));
    assert_eq!(board_titles(&canvas.files), ["Main", "Other Page"]);
}

#[tokio::test(start_paused = true)]
async fn the_other_boards_stay_when_one_fails_or_never_answers_or_never_comes_up() {
    let mounted = vec![
        board_frame("Fails.dc.html", || Say::Fails),
        board_frame("Hangs.dc.html", || Say::Hangs),
        drawn("Good.dc.html"),
    ];
    let marked = [
        "Good.dc.html",
        "Fails.dc.html",
        "Hangs.dc.html",
        "Absent.dc.html",
    ];
    let read = Canvas::with(&marked, mounted).read().await;
    assert_eq!(read.reports, ["boards_missing"]);
    let files = read.files();
    assert!(text_of(&files, "index.html").contains("<h1>Good.dc.html</h1>"));
    for path in ["board-02.html", "board-03.html", "board-04.html"] {
        assert!(text_of(&files, path).contains(NOT_COPIED));
    }
}

#[tokio::test(start_paused = true)]
async fn boards_are_copied_after_the_content_was_stuck_for_a_moment() {
    let read = Canvas {
        stuck_for: Duration::from_millis(500),
        ..Canvas::with(&["Good.dc.html"], vec![drawn("Good.dc.html")])
    };
    let files = read.read().await.files();
    assert!(text_of(&files, "index.html").contains("<h1>Good.dc.html</h1>"));
}

#[tokio::test(start_paused = true)]
async fn a_board_that_shares_its_address_is_never_asked_for() {
    let marked = ["Good.dc.html", "Dup A.dc.html", "Dup-A.dc.html"];
    let read = Canvas::with(&marked, vec![drawn("Good.dc.html")])
        .read()
        .await;
    assert!(read.reports.is_empty());
    assert!(text_of(&read.files(), "board-02.html").contains(NOT_COPIED));

    let marked = [
        "Dup A.dc.html",
        "Dup-A.dc.html",
        "\u{65e5}\u{672c}.dc.html",
        "Unique.dc.html",
    ];
    let read = Canvas::with(&marked, Vec::new()).read().await;
    read.refusal();
    assert_eq!(read.addresses, ["#artboard-unique"]);
    assert_eq!(read.reports, ["no_board_read"]);
}

#[tokio::test(start_paused = true)]
async fn a_page_that_is_closed_under_the_copy_is_refused() {
    let early = Canvas {
        gone_when_marked: true,
        ..Canvas::default()
    };
    let destroyed = Arc::new(AtomicBool::new(false));
    let closing = Arc::clone(&destroyed);
    let last = board_frame("A.dc.html", move || {
        closing.store(true, Ordering::SeqCst);
        Say::Value(saved_page("<body>A</body>", ""))
    });
    let late = Canvas {
        destroyed,
        ..Canvas::with(&["A.dc.html"], vec![last])
    };
    for canvas in [early, late] {
        let read = canvas.read().await;
        assert_eq!(
            read.refusal(),
            "Kangentic is closing its windows. Try again."
        );
        assert!(read.reports.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn no_read_of_a_board_runs_past_the_deadline_of_them_all() {
    let started = Arc::new(AtomicUsize::new(0));
    let hangs = |file| {
        let started = Arc::clone(&started);
        board_frame(file, move || {
            started.fetch_add(1, Ordering::SeqCst);
            Say::Hangs
        })
    };
    let mounted = vec![hangs("A.dc.html"), hangs("B.dc.html")];
    let read = Canvas::with(&["A.dc.html", "B.dc.html"], mounted)
        .read()
        .await;
    read.refusal();
    assert_eq!(started.load(Ordering::SeqCst), 1);
    // The deadline for two boards is under the 30 s one board has.
    assert!(read.elapsed_ms < 30_000);
}

#[tokio::test(start_paused = true)]
async fn a_board_over_25_mb_is_too_large_and_a_later_one_is_kept() {
    let large = "a".repeat(25 * 1024 * 1024);
    let big = board_frame("Big.dc.html", move || {
        Say::Value(saved_page(&format!("<body>{large}</body>"), ""))
    });
    let read = Canvas::with(
        &["Big.dc.html", "Small.dc.html"],
        vec![big, drawn("Small.dc.html")],
    );
    let read = read.read().await;
    assert!(read.reports.is_empty());
    let files = read.files();
    let first = text_of(&files, "index.html");
    assert!(first.contains("larger than 25 MB") && !first.contains("did not show it in time"));
    assert!(text_of(&files, "board-02.html").contains("<h1>Small.dc.html</h1>"));
}

#[tokio::test(start_paused = true)]
async fn a_board_is_read_on_its_second_look_and_then_left_alone() {
    let looks = Arc::new(AtomicUsize::new(0));
    let reads = Arc::new(AtomicUsize::new(0));
    let (seen, taken) = (Arc::clone(&looks), Arc::clone(&reads));
    let done = Frame::new("Done.dc.html", move |script| {
        if is_serializer(script) {
            taken.fetch_add(1, Ordering::SeqCst);
            let html = format!("<body>looks-{}</body>", seen.load(Ordering::SeqCst));
            return Say::Value(saved_page(&html, ""));
        }
        seen.fetch_add(1, Ordering::SeqCst);
        Say::Value(json!({ "file": "Done.dc.html", "drawn": true }))
    });
    // The second never comes up, so the read goes on until the deadline.
    let read = Canvas::with(&["Done.dc.html", "Absent.dc.html"], vec![Arc::new(done)]);
    let files = read.read().await.files();
    assert!(text_of(&files, "index.html").contains("looks-2"));
    assert_eq!(
        (looks.load(Ordering::SeqCst), reads.load(Ordering::SeqCst)),
        (2, 1)
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_that_is_no_canvas_is_none() {
    for (list, expected) in [
        (Value::Null, [].as_slice()),
        (json!({ "boards": {} }), &[]),
        // The list is there, and the page is not marked as this code knows it.
        (
            json!({ "boards": { "Main.dc.html": {} } }),
            &["canvas_without_boards"],
        ),
    ] {
        let read = Canvas {
            list,
            ..Canvas::default()
        };
        let read = read.read().await;
        assert!(read.result.unwrap().is_none());
        assert_eq!(read.reports, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn a_canvas_link_is_named_by_its_own_title_or_else_by_the_tab() {
    for (title, tab_title, expected) in [
        (json!("Brand board"), "Tab title", "Brand board"),
        (Value::Null, "Tab title", "Tab title"),
        (Value::Null, "", "Original"),
    ] {
        let content = Frame::new(CONTENT, move |script| {
            Say::Value(if script == READ_LIST_SCRIPT {
                json!({ "title": title, "boards": { "Main.dc.html": {} } })
            } else {
                json!([{ "file": "Main.dc.html" }])
            })
        });
        let page = shell(
            Arc::new(content.holding(vec![drawn("Main.dc.html")])),
            tab_title,
        );
        let original = opened(copier(page).copy(ARTIFACT, CLAUDE).await);
        assert_eq!((original.name.as_str(), original.kind), (expected, CLAUDE));
        assert_eq!(original.url.as_deref(), Some(ARTIFACT));
        assert!(text_of(&original.files, "index.html").contains("<h1>Main.dc.html</h1>"));
    }
}

/// An agent's browser: what each read answers in turn, and what opening says.
struct Browser {
    owner: String,
    reads: Mutex<VecDeque<std::result::Result<PaneAnswer, DriveRefusal>>>,
    opening: Mutex<Option<std::result::Result<Option<&'static str>, DriveRefusal>>>,
    scripts: Mutex<Vec<String>>,
}

impl Browser {
    fn new(owner: String, reads: Vec<std::result::Result<PaneAnswer, DriveRefusal>>) -> Self {
        Self {
            owner,
            reads: Mutex::new(reads.into()),
            opening: Mutex::default(),
            scripts: Mutex::default(),
        }
    }

    fn opening(self, answer: std::result::Result<Option<&'static str>, DriveRefusal>) -> Self {
        *self.opening.lock().unwrap() = Some(answer);
        self
    }
}

#[async_trait]
impl CallerBrowser for Browser {
    fn owner(&self) -> Option<&str> {
        Some(&self.owner)
    }

    async fn read(&self, script: String) -> std::result::Result<PaneAnswer, DriveRefusal> {
        self.scripts.lock().unwrap().push(script);
        self.reads.lock().unwrap().pop_front().unwrap()
    }

    async fn open(&self) -> std::result::Result<Option<&'static str>, DriveRefusal> {
        self.opening.lock().unwrap().take().unwrap()
    }
}

const PRICING: &str = "http://localhost:3000/pricing";

fn shows(url: &str, page: Value) -> std::result::Result<PaneAnswer, DriveRefusal> {
    Ok(PaneAnswer {
        evaluated: Ok(page),
        url: url.to_owned(),
        files: Arc::new(Site::of("abc")),
        note: None,
    })
}

fn no_pane() -> std::result::Result<PaneAnswer, DriveRefusal> {
    Err(DriveRefusal::new("no-pane-open", "You have no page open."))
}

fn task(read: std::result::Result<PaneAnswer, DriveRefusal>) -> Browser {
    Browser::new("t1".to_owned(), vec![read])
}

#[tokio::test]
async fn the_page_in_an_agents_browser_is_saved_at_its_own_width() {
    let mut page = saved_page("<h1>Plans</h1><img src=\"kng-image-0\">", "Pricing");
    page["width"] = json!(1440.4);
    page["images"] = json!(["http://localhost:3000/logo.png"]);
    let captured = original_from_pane(&task(shows(PRICING, page)))
        .await
        .unwrap();
    let original = captured.held;
    assert_eq!(captured.note, None);
    assert_eq!(
        (original.name.as_str(), original.url.as_deref()),
        ("Pricing", Some(PRICING))
    );
    assert!(original.captured);
    assert_eq!(
        text_of(&original.files, "index.html"),
        "<h1>Plans</h1><img src=\"data:image/png;base64,YWJj\">"
    );
    let manifest: Value = serde_json::from_str(&text_of(&original.files, "canvas.json")).unwrap();
    assert_eq!(
        manifest["boards"],
        json!([{ "file": "index.html", "title": "Pricing", "width": 1440 }])
    );
}

#[tokio::test]
async fn a_page_that_cannot_be_captured_says_what_to_do() {
    let unsettled = PaneAnswer {
        evaluated: Err("did not settle".to_owned()),
        url: PRICING.to_owned(),
        files: Arc::new(Site::of("")),
        note: None,
    };
    let blank = || shows("about:blank", saved_page("", ""));
    let off = Err(DriveRefusal::new(
        "automation-disabled",
        "Browser automation is turned off.",
    ));
    for (read, kind, detail) in [
        (
            off,
            "automation-disabled",
            "Browser automation is turned off.",
        ),
        (
            blank(),
            "page-not-saved",
            "Your browser shows no web page. Open the app's page in it first (kangentic_browser_open_pane), served from the current code.",
        ),
        (
            Ok(unsettled),
            "page-not-saved",
            "The page in your browser could not be read: did not settle",
        ),
        (
            shows(PRICING, json!({ "html": "x" })),
            "page-not-saved",
            "The page in your browser could not be read.",
        ),
        (no_pane(), "no-pane-open", "You have no page open."),
    ] {
        let refusal = kit_from_pane(&task(read), &[]).await.err().unwrap();
        assert_eq!((refusal.kind, refusal.detail.as_str()), (kind, detail));
    }
    let refusal = original_from_pane(&task(blank())).await.err().unwrap();
    assert_eq!(
        refusal.detail,
        "Your browser shows no web page. Open the app's page in it first (kangentic_browser_open_pane), or pass path to a screenshot of the app."
    );
    let large = saved_page(&"x".repeat(26 * 1024 * 1024), "");
    let refusal = original_from_pane(&task(shows(PRICING, large)))
        .await
        .err()
        .unwrap();
    assert_eq!(
        refusal.detail,
        "That page is larger than 25 MB. Pass path to a screenshot of it instead."
    );
}

#[tokio::test]
async fn a_kit_is_of_the_page_and_the_parts_asked_for() {
    let mut page = saved_page("<main>Plans</main>", "Pricing");
    page["fragments"] = json!([null]);
    let browser = task(shows(PRICING, page));
    let captured = kit_from_pane(&browser, &[".card".to_owned()])
        .await
        .unwrap();
    assert_eq!(captured.held.url, PRICING);
    assert!(captured.held.kit.page.contains("Plans"));
    assert_eq!(captured.held.kit.fragments, [None]);
    assert!(browser.scripts.lock().unwrap()[0].contains("[\".card\"]"));
}

#[tokio::test]
async fn a_design_agent_with_no_page_has_one_opened() {
    let served = "http://127.0.0.1:7123/";
    let designer = || {
        let reads = vec![no_pane(), shows(served, saved_page("<h1>Board</h1>", ""))];
        Browser::new(design_agent_browser_owner("t1"), reads)
    };
    let note = "The served build is not ready, so this is the last page.";
    for (opener_note, expected) in [
        (None, CAPTURE_OPENED_PAGE_NOTE.to_owned()),
        (Some(note), format!("{CAPTURE_OPENED_PAGE_NOTE} {note}")),
    ] {
        let kit = kit_from_pane(&designer().opening(Ok(opener_note)), &[])
            .await
            .unwrap();
        assert_eq!(
            (kit.held.url.as_str(), kit.note.as_deref()),
            (served, Some(expected.as_str()))
        );
        let original = original_from_pane(&designer().opening(Ok(opener_note)))
            .await
            .unwrap();
        assert_eq!(original.note, Some(expected));
    }
    // The opener's refusal goes to the agent, and the page is not read again.
    let refused = designer().opening(Err(DriveRefusal::new("no-url", "Pass url.")));
    assert_eq!(
        kit_from_pane(&refused, &[]).await.err().unwrap().kind,
        "no-url"
    );
    assert_eq!(refused.scripts.lock().unwrap().len(), 1);
}

const LET_GO: &str = "The user has this page.";

/// The page as it is read after its user took it back.
fn with_a_note(read: std::result::Result<PaneAnswer, DriveRefusal>) -> PaneAnswer {
    PaneAnswer {
        note: Some(LET_GO),
        ..read.ok().unwrap()
    }
}

/// The driver says it once, so an answer without it would leave the agent with a history that it takes for whole.
#[tokio::test]
async fn a_capture_says_what_the_driver_said_of_the_page() {
    let page = || with_a_note(shows(PRICING, saved_page("<h1>Plans</h1>", "")));
    let original = original_from_pane(&task(Ok(page()))).await.unwrap();
    assert_eq!(original.note.as_deref(), Some(LET_GO));
    let kit = kit_from_pane(&task(Ok(page())), &[]).await.unwrap();
    assert_eq!(kit.note.as_deref(), Some(LET_GO));

    let opener_note = "This is the last page.";
    let reads = vec![no_pane(), Ok(page())];
    let designer = Browser::new(design_agent_browser_owner("t1"), reads);
    let opened = original_from_pane(&designer.opening(Ok(Some(opener_note)))).await;
    assert_eq!(
        opened.unwrap().note.unwrap(),
        format!("{CAPTURE_OPENED_PAGE_NOTE} {opener_note} {LET_GO}")
    );

    // A page that is not one to save takes the place of the capture, and has the note too.
    let broken = PaneAnswer {
        evaluated: Err("did not settle".to_owned()),
        ..page()
    };
    let large = saved_page(&"x".repeat(26 * 1024 * 1024), "");
    for unfit in [
        broken,
        with_a_note(shows("about:blank", saved_page("", ""))),
        with_a_note(shows(PRICING, large)),
    ] {
        let refusal = original_from_pane(&task(Ok(unfit))).await.err().unwrap();
        assert_eq!(refusal.kind, "page-not-saved");
        let ending = format!(" {LET_GO}");
        assert!(refusal.detail.ends_with(&ending), "{}", refusal.detail);
    }
}

#[test]
fn a_page_of_a_live_link_is_known_until_it_closes() {
    let guests = LiveLinkGuests::default();
    guests.mark(7);
    assert!(guests.contains(7) && !guests.contains(8));
    guests.forget(7);
    assert!(!guests.contains(7));
}

#[tokio::test(start_paused = true)]
async fn a_web_page_over_25_mb_is_refused_and_not_kept() {
    let large = "x".repeat(25 * 1024 * 1024 + 1);
    let main = Frame::new("https://example.com/big", move |script| {
        if script == PAGE_ANSWER_SCRIPT {
            let address = "https://example.com/big";
            return Say::Value(
                json!({ "address": address, "status": 200, "asksForPassword": false }),
            );
        }
        plain_page(&large, "Big", script)
    });
    let link = LinkRequest {
        project_id: "p".to_owned(),
        task_id: "t".to_owned(),
        url: Url::parse("https://example.com/big").unwrap(),
        kind: LocalArtifactOriginalKind::Web,
    };
    let copier = copier(Page::new(Arc::new(main), ""));
    let refused = copier.originals.original_from_link(&link).await;
    assert_eq!(
        refused.err().unwrap().to_string(),
        "That page is larger than 25 MB."
    );
}

#[tokio::test(start_paused = true)]
async fn a_frame_of_another_site_inside_an_artifact_is_not_taken_for_it() {
    let other = Frame::new("https://example.com/embedded", |script| {
        plain_page("<h1>Embedded</h1>", "Embedded", script)
    });
    let content = Frame::new(CONTENT, |script| {
        if script == HOLDS_ONLY_A_FRAME_SCRIPT {
            return Say::Value(json!(true));
        }
        plain_page("<h1>The artifact</h1>", "Sums", script)
    });
    let page = shell(Arc::new(content.holding(vec![Arc::new(other)])), "Claude");
    let original = opened(copier(page).copy(ARTIFACT, CLAUDE).await);
    assert_eq!(
        text_of(&original.files, "index.html"),
        "<h1>The artifact</h1>"
    );
}

#[tokio::test(start_paused = true)]
async fn a_board_that_is_not_drawn_yet_is_not_read() {
    let looks = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&looks);
    let late = Frame::new("Late.dc.html", move |script| {
        if is_serializer(script) {
            let html = format!("<body>looks-{}</body>", seen.load(Ordering::SeqCst));
            return Say::Value(saved_page(&html, ""));
        }
        let look = seen.fetch_add(1, Ordering::SeqCst) + 1;
        Say::Value(json!({ "file": "Late.dc.html", "drawn": look > 1 }))
    });
    let read = Canvas::with(&["Late.dc.html", "Absent.dc.html"], vec![Arc::new(late)]);
    let files = read.read().await.files();
    assert!(text_of(&files, "index.html").contains("looks-3"));
}

#[tokio::test]
async fn a_brought_file_over_25_mb_is_refused() {
    let conversions = conversions(Platform::Linux);
    // Four characters of base64 are three bytes.
    let data = "AAAA".repeat(25 * 1024 * 1024 / 3 + 1);
    let refused = original_from_file(&conversions, Some("big.txt"), Some(&data)).await;
    assert_eq!(
        refused.err().unwrap().to_string(),
        "That file is larger than 25 MB."
    );
}
