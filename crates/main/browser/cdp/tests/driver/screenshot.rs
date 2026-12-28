//! A screenshot that fits: its pane, its budget, and the page as it is by the time Chromium draws it.
//!
//! The cases are those of the original's `devtools-screenshot-budget` and `devtools-screenshot-prune` tests.
//! The notes and the plain texts are in the recordings `capture-note` and `capture-refusal`.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use kangentic_browser_cdp::capture_bounds::{CssRect, GuestCaptureSurface, Size, WidgetSource};
use kangentic_browser_cdp::page_read::PAGE_READ_TIMEOUT;
use kangentic_browser_cdp::{
    CaptureEmulation as Emulation, CaptureExceedsSurfaceError, CaptureOvershoot as Overshoot,
    CaptureReplan as Replan, DEFAULT_INLINE_BYTE_CEILING, DevTools, DeviceMetrics, DiskShotFiles,
    DriverError, ElementScreenshot, FileReason, ImageFormat, PageDriver, RefusedTarget, Screenshot,
    ScreenshotImage, ScreenshotOptions, ShotFile, ShotFiles, ShotFolder, WindowState, prune_shots,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::time::sleep;

use crate::fake_page::{FakePage, ReplyRule};

/// An image the page answers with: its size, and its length in bytes.
type Picture = (u32, u32, usize);

/// Changes the page as it is asked something, and answers.
type Act<Answer> = Box<dyn Fn(&mut Stage) -> Answer + Send>;

/// What the page is and does. The parts a test leaves alone make a plain 1280x720 page.
struct Stage {
    /// What the page says about itself. `None` when it cannot answer.
    reading: Option<Value>,
    /// How many times it was asked, and how many of those came before the first capture.
    readings: usize,
    readings_before_capture: usize,
    /// Turns the page into something else for the readings that follow, by the number of the reading.
    on_reading: Option<Act<()>>,
    reading_takes: u64,
    /// What never answers: `reading`, or a method.
    silent: Option<&'static str>,
    has_layout: bool,
    /// Left, top, width and height of the element a selector finds.
    element: Option<[f64; 4]>,
    /// The corners the page gives for it, when they are not those of `element`. `null` refuses.
    corners: Option<Value>,
    /// The parameters of every capture.
    requests: Vec<Value>,
    capture_takes: u64,
    /// The image for the newest request.
    picture: Act<Option<Picture>>,
}

impl Stage {
    /// The size Chromium gives a clip at display scale 1, or `otherwise` for a request with no clip.
    fn as_chromium_sizes_it(&self, otherwise: (u32, u32)) -> (u32, u32) {
        let clip = &self.requests.last().unwrap()["clip"];
        let side = |name: &str| {
            let side = clip[name].as_f64()? * clip["scale"].as_f64()?;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a small size"
            )]
            Some(side.round() as u32)
        };
        side("width").zip(side("height")).unwrap_or(otherwise)
    }

    fn clip(&self, request: usize) -> &Value {
        &self.requests[request]["clip"]
    }
}

fn page_of(width: f64, height: f64, ratio: f64, content: (f64, f64)) -> Value {
    json!({
        "width": width, "height": height, "devicePixelRatio": ratio, "scrollX": 0, "scrollY": 0,
        "contentWidth": content.0, "contentHeight": content.1,
    })
}

/// A real header, padded to `length`. The driver reads the size out of it.
fn encoded(format: &Value, (width, height, length): Picture) -> String {
    let mut bytes = if format == "png" {
        let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        header.extend(width.to_be_bytes());
        header.extend(height.to_be_bytes());
        header
    } else {
        let side = |side: u32| u16::try_from(side).unwrap().to_be_bytes();
        let mut header = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8];
        header.extend(side(height));
        header.extend(side(width));
        header
    };
    bytes.resize(length, 0);
    STANDARD.encode(bytes)
}

fn answer(value: Value) -> ReplyRule {
    ReplyRule {
        value: Some(value),
        ..ReplyRule::default()
    }
}

/// The page's answer to one command.
fn reply(stage: &mut Stage, method: &str, params: &Value) -> ReplyRule {
    let expression = params["expression"].as_str().unwrap_or_default();
    let is_reading = expression.contains("contentWidth");
    if stage.silent == Some(if is_reading { "reading" } else { method }) {
        return ReplyRule {
            never: true,
            ..ReplyRule::default()
        };
    }
    let reading = stage
        .reading
        .clone()
        .unwrap_or(json!({ "width": 1280, "height": 720 }));
    match method {
        "Runtime.evaluate" if is_reading => {
            let found = stage.reading.clone();
            stage.readings += 1;
            if let Some(change) = stage.on_reading.take() {
                change(stage);
                stage.on_reading = Some(change);
            }
            ReplyRule {
                after_ms: Some(stage.reading_takes).filter(|takes| *takes > 0),
                refuse: found.is_none().then(|| "renderer blocked".into()),
                value: Some(json!({ "result": { "value": found } })),
                ..ReplyRule::default()
            }
        }
        "Runtime.evaluate" if expression == "window.devicePixelRatio" => {
            answer(json!({ "result": { "value": reading["devicePixelRatio"] } }))
        }
        "Page.getLayoutMetrics" if stage.has_layout => answer(json!({
            "cssLayoutViewport": { "clientWidth": reading["width"], "clientHeight": reading["height"] },
            "cssContentSize": { "width": reading["contentWidth"], "height": reading["contentHeight"] },
        })),
        "DOM.getDocument" => answer(json!({ "root": { "nodeId": 1, "backendNodeId": 1 } })),
        "DOM.querySelector" => {
            answer(json!({ "nodeId": if stage.element.is_some() { 5 } else { 0 } }))
        }
        "DOM.getBoxModel" => {
            let [x, y, width, height] = stage.element.unwrap();
            let (right, bottom) = (x + width, y + height);
            let upright = json!([x, y, right, y, right, bottom, x, bottom]);
            let quad = stage.corners.clone().unwrap_or(upright);
            if quad.is_null() {
                return ReplyRule {
                    refuse: Some("Could not compute box model.".into()),
                    ..ReplyRule::default()
                };
            }
            answer(json!({ "model": {
                "content": quad, "padding": quad, "border": quad, "margin": quad,
                "width": width, "height": height,
            } }))
        }
        "Page.captureScreenshot" => {
            if stage.requests.is_empty() {
                stage.readings_before_capture = stage.readings;
            }
            stage.requests.push(params.clone());
            let picture = std::mem::replace(&mut stage.picture, Box::new(|_| None));
            let taken = picture(stage);
            stage.picture = picture;
            ReplyRule {
                after_ms: Some(stage.capture_takes).filter(|takes| *takes > 0),
                ..answer(taken.map_or(
                    json!({}),
                    |taken| json!({ "data": encoded(&params["format"], taken) }),
                ))
            }
        }
        _ => ReplyRule::default(),
    }
}

struct Studio {
    stage: Arc<Mutex<Stage>>,
    page: FakePage,
    driver: PageDriver,
}

impl Studio {
    /// Answers every capture with `picture`. No window can be read, so nothing draws the page.
    fn new(picture: impl Fn(&mut Stage) -> Option<Picture> + Send + 'static) -> Self {
        let stage = Arc::new(Mutex::new(Stage {
            reading: Some(page_of(1280.0, 720.0, 1.0, (1280.0, 2000.0))),
            readings: 0,
            readings_before_capture: 0,
            on_reading: None,
            reading_takes: 0,
            silent: None,
            has_layout: true,
            element: None,
            corners: None,
            requests: Vec::new(),
            capture_takes: 0,
            picture: Box::new(picture),
        }));
        let page = FakePage::new(Vec::new());
        let scripted = Arc::clone(&stage);
        page.change(|state| {
            state.script = Some(Arc::new(move |method, params| {
                Some(reply(&mut scripted.lock().unwrap(), method, params))
            }));
        });
        let driver = PageDriver::new(
            Arc::new(page.clone()),
            Arc::new(page.clone()),
            Handle::current(),
        );
        assert!(driver.attach());
        Self {
            stage,
            page,
            driver,
        }
    }

    /// Images of `lengths` bytes, the last one again and again.
    fn of_lengths(lengths: &'static [usize]) -> Self {
        Self::new(move |stage| {
            let length = lengths[(stage.requests.len() - 1).min(lengths.len() - 1)];
            Some((1280, 720, length))
        })
    }

    fn stage(&self) -> MutexGuard<'_, Stage> {
        self.stage.lock().unwrap()
    }

    async fn emulate(&self, width: f64, height: f64) {
        let device_scale_factor = 0.0;
        let metrics = DeviceMetrics {
            width,
            height,
            device_scale_factor,
        };
        assert!(self.driver.set_device_metrics(metrics).await);
    }

    async fn viewport(
        &self,
        options: ScreenshotOptions,
    ) -> Result<Option<Screenshot>, DriverError> {
        self.driver.screenshot(false, options).await
    }

    async fn full_page(
        &self,
        options: ScreenshotOptions,
    ) -> Result<Option<Screenshot>, DriverError> {
        self.driver.screenshot(true, options).await
    }

    async fn element(&self, options: ScreenshotOptions) -> Result<Option<Screenshot>, DriverError> {
        match self.driver.screenshot_element(".panel", options).await? {
            ElementScreenshot::Taken(shot) => Ok(Some(*shot)),
            ElementScreenshot::NoImage => Ok(None),
            ElementScreenshot::SelectorNotFound => panic!("the element was not found"),
        }
    }
}

const PANE: GuestCaptureSurface = GuestCaptureSurface {
    widget: Size {
        width: 740.0,
        height: 749.0,
    },
    widget_source: WidgetSource::Reported,
    display_scale: 1.0,
    current: None,
};

/// A page with a window of its own, so nothing bounds it.
fn unbounded() -> ScreenshotOptions {
    ScreenshotOptions::new(None)
}

fn in_pane() -> ScreenshotOptions {
    ScreenshotOptions::new(Some(PANE))
}

fn budget(max_bytes: u64, options: ScreenshotOptions) -> ScreenshotOptions {
    ScreenshotOptions {
        max_bytes: Some(max_bytes),
        ..options
    }
}

fn refusal(result: Result<Option<Screenshot>, DriverError>) -> CaptureExceedsSurfaceError {
    match result {
        Err(DriverError::CaptureExceedsSurface(refusal)) => *refusal,
        other => panic!("the image was not refused: {other:?}"),
    }
}

fn is_inline(shot: &Screenshot) -> bool {
    matches!(shot.image, ScreenshotImage::Inline { .. })
}

/// Close enough for a density worked out in steps.
fn assert_near(found: f64, expected: f64) {
    assert!((found - expected).abs() < 1e-5, "{found} is not {expected}");
}

#[tokio::test(start_paused = true)]
async fn hands_over_an_image_inside_the_budget() {
    let studio = Studio::of_lengths(&[500_000]);
    studio.stage().reading = Some(page_of(1280.0, 720.0, 2.0, (1280.0, 2000.0)));
    let shot = studio
        .viewport(budget(1_000_000, unbounded()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(studio.stage().requests.len(), 1);
    let mut described = json!(shot);
    let base64 = described["base64"].take();
    assert_eq!(
        base64.as_str().unwrap().len(),
        500_000_usize.div_ceil(3) * 4
    );
    // The agent reads this, so the names and their order are the original's.
    let expected = concat!(
        r#"{"mode":"inline","base64":null,"format":"png","byteLength":500000,"width":1280,"height":720,"#,
        r#""viewportWidth":1280,"viewportHeight":720,"deviceScaleFactor":2,"pixelsPerCssPixel":2,"#,
        r#""metricsAvailable":true,"scale":1,"fullPage":false,"elementClip":null,"retries":0,"note":null}"#
    );
    assert_eq!(described.to_string(), expected);
}

#[tokio::test(start_paused = true)]
async fn lowers_the_quality_until_the_image_fits() {
    let cases: [(&'static [usize], u64, &[i64]); 2] = [
        (&[800_000, 400_000], 600_000, &[70]),
        (
            &[500_000, 500_000, 500_000, 500_000, 150_000],
            200_000,
            &[70, 55, 40, 35],
        ),
    ];
    for (lengths, limit, qualities) in cases {
        let studio = Studio::of_lengths(lengths);
        let shot = studio
            .viewport(budget(limit, unbounded()))
            .await
            .unwrap()
            .unwrap();
        assert!(is_inline(&shot));
        assert_eq!(shot.format, ImageFormat::Jpeg);
        assert_eq!(shot.retries as usize, qualities.len());
        let stage = studio.stage();
        assert_eq!(stage.requests[0]["format"], "png");
        assert_eq!(stage.requests[0].get("quality"), None);
        let asked: Vec<_> = stage.requests[1..]
            .iter()
            .map(|request| (&request["format"], request["quality"].as_i64().unwrap()))
            .collect();
        let expected: Vec<_> = qualities
            .iter()
            .map(|quality| (json!("jpeg"), *quality))
            .collect();
        assert!(
            asked
                .iter()
                .zip(&expected)
                .all(|(asked, expected)| *asked.0 == expected.0)
        );
        assert_eq!(
            asked.iter().map(|asked| asked.1).collect::<Vec<_>>(),
            qualities
        );
    }
}

/// The quality the caller named is where the retries start from.
#[tokio::test(start_paused = true)]
async fn starts_from_the_quality_it_was_given() {
    type Asked = (&'static str, Option<i64>);
    let cases: [(ImageFormat, Option<i64>, &[Asked]); 3] = [
        (
            ImageFormat::Jpeg,
            None,
            &[
                ("jpeg", None),
                ("jpeg", Some(55)),
                ("jpeg", Some(40)),
                ("jpeg", Some(35)),
            ],
        ),
        (
            ImageFormat::Jpeg,
            Some(90),
            &[
                ("jpeg", Some(90)),
                ("jpeg", Some(75)),
                ("jpeg", Some(60)),
                ("jpeg", Some(45)),
                ("jpeg", Some(35)),
            ],
        ),
        // Already under the lowest, so the next thing to go is pixels.
        (
            ImageFormat::Png,
            Some(30),
            &[("png", Some(30)), ("jpeg", Some(30))],
        ),
    ];
    for (format, quality, expected) in cases {
        let studio = Studio::of_lengths(&[500_000]);
        let options = ScreenshotOptions {
            format,
            quality,
            ..budget(200_000, unbounded())
        };
        studio.viewport(options).await.unwrap().unwrap();
        let stage = studio.stage();
        // The rest keep the quality and ask for fewer pixels.
        assert_eq!(stage.requests.len(), expected.len() + 3);
        let last = *expected.last().unwrap();
        for (index, request) in stage.requests.iter().enumerate() {
            let asked = (
                request["format"].as_str().unwrap(),
                request.get("quality").and_then(Value::as_i64),
            );
            assert_eq!(asked, expected.get(index).copied().unwrap_or(last));
            assert_eq!(request.get("clip").is_some(), index >= expected.len());
        }
        assert_near(stage.clip(expected.len())["scale"].as_f64().unwrap(), 0.8);
    }
}

#[tokio::test(start_paused = true)]
async fn gives_up_pixels_last_and_then_writes_a_file() {
    let project = tempfile::tempdir().unwrap();
    let studio = Studio::of_lengths(&[500_000]);
    let folder = ShotFolder::new(project.path(), Arc::new(DiskShotFiles));
    studio
        .page
        .change(|state| state.shot_folder = Some(folder.clone()));
    let shot = studio
        .viewport(budget(200_000, unbounded()))
        .await
        .unwrap()
        .unwrap();
    assert_near(shot.scale, 0.5);
    let ScreenshotImage::File {
        file_path,
        file_uri,
        reason,
    } = shot.image
    else {
        panic!("the image was handed over");
    };
    assert_eq!(reason, FileReason::OverMaxBytes);
    assert!(file_uri.starts_with("file://"));
    assert!(Path::new(&file_path).starts_with(project.path()));
    assert_eq!(fs::read(&file_path).unwrap().len(), 500_000);
    {
        let stage = studio.stage();
        assert_eq!(stage.requests.len(), 8);
        // A lower quality asks for the viewport as it is. A smaller image needs a clip to shrink.
        assert!(
            stage.requests[..5]
                .iter()
                .all(|request| request.get("clip").is_none())
        );
        for (request, scale) in (5..).zip([0.8, 0.6, 0.5]) {
            assert_eq!(stage.clip(request)["width"], 1280.0);
            assert_near(stage.clip(request)["scale"].as_f64().unwrap(), scale);
        }
    }
    folder.reset();
    assert!(!Path::new(&file_path).exists());
}

#[tokio::test(start_paused = true)]
async fn writes_a_file_past_the_inline_ceiling() {
    let small_ceiling = ScreenshotOptions {
        inline_ceiling: 100_000,
        ..unbounded()
    };
    let past_default: &'static [usize] = &[3_600_000];
    assert!(past_default[0] as u64 > DEFAULT_INLINE_BYTE_CEILING);
    for (lengths, options) in [(past_default, unbounded()), (&[200_000], small_ceiling)] {
        let project = tempfile::tempdir().unwrap();
        let studio = Studio::of_lengths(lengths);
        // With no project there is no file, and the agent still gets its image.
        assert!(is_inline(&studio.viewport(options).await.unwrap().unwrap()));
        let folder = ShotFolder::new(project.path(), Arc::new(DiskShotFiles));
        studio.page.change(|state| state.shot_folder = Some(folder));
        let shot = studio.viewport(options).await.unwrap().unwrap();
        assert!(matches!(
            shot.image,
            ScreenshotImage::File {
                reason: FileReason::OverInlineCeiling,
                ..
            }
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn weighs_the_budget_against_the_ceiling() {
    // A budget of nothing is no budget.
    let studio = Studio::of_lengths(&[500_000]);
    let shot = studio
        .viewport(budget(0, unbounded()))
        .await
        .unwrap()
        .unwrap();
    assert!(is_inline(&shot));
    assert_eq!(shot.retries, 0);

    // The lower of the two starts the retries. Past both, the ceiling is what the agent hears of.
    for (max_bytes, inline_ceiling) in [(1_000_000, 100_000), (100_000, 150_000)] {
        let project = tempfile::tempdir().unwrap();
        let studio = Studio::of_lengths(&[200_000]);
        let folder = ShotFolder::new(project.path(), Arc::new(DiskShotFiles));
        studio.page.change(|state| state.shot_folder = Some(folder));
        let options = ScreenshotOptions {
            inline_ceiling,
            ..budget(max_bytes, unbounded())
        };
        let shot = studio.viewport(options).await.unwrap().unwrap();
        assert_eq!(shot.retries, 7);
        assert!(matches!(
            shot.image,
            ScreenshotImage::File {
                reason: FileReason::OverInlineCeiling,
                ..
            }
        ));
    }
}

/// The agent reads this, so the names and their order are the original's.
#[tokio::test(start_paused = true)]
async fn describes_an_image_in_a_file() {
    let project = tempfile::tempdir().unwrap();
    let studio = Studio::of_lengths(&[200_000]);
    studio.stage().element = Some([10.0, 20.0, 80.0, 40.0]);
    let folder = ShotFolder::new(project.path(), Arc::new(DiskShotFiles));
    studio.page.change(|state| state.shot_folder = Some(folder));
    let options = ScreenshotOptions {
        inline_ceiling: 100_000,
        ..unbounded()
    };
    let mut described = json!(studio.element(options).await.unwrap().unwrap());
    let path = described["filePath"].take();
    assert!(Path::new(path.as_str().unwrap()).is_file());
    let address = described["fileUri"].take();
    assert!(address.as_str().unwrap().starts_with("file:///"));
    let expected = concat!(
        r#"{"mode":"file","filePath":null,"fileUri":null,"reason":"over-inline-ceiling","format":"jpeg","#,
        r#""byteLength":200000,"width":1280,"height":720,"viewportWidth":1280,"viewportHeight":720,"#,
        r#""deviceScaleFactor":1,"pixelsPerCssPixel":0.5,"metricsAvailable":true,"scale":0.5,"fullPage":false,"#,
        r#""elementClip":{"selector":".panel","box":{"x":10,"y":20,"width":80,"height":40}},"retries":7,"note":null}"#
    );
    assert_eq!(described.to_string(), expected);
}

/// A disk that is full or read-only.
struct BrokenDisk {
    has_folder: bool,
}

impl ShotFiles for BrokenDisk {
    fn create_folder(&self, _: &Path) -> io::Result<()> {
        self.has_folder
            .then_some(())
            .ok_or_else(|| io::ErrorKind::PermissionDenied.into())
    }
    fn files(&self, _: &Path) -> io::Result<Vec<ShotFile>> {
        Ok(Vec::new())
    }
    fn write(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        assert!(self.has_folder, "nothing is written without a folder");
        Err(io::ErrorKind::StorageFull.into())
    }
    fn remove(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn remove_folder(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
    fn random(&self) -> [u8; 3] {
        [0; 3]
    }
}

#[tokio::test(start_paused = true)]
async fn hands_over_an_image_it_cannot_write() {
    for has_folder in [false, true] {
        let studio = Studio::of_lengths(&[500_000]);
        let folder = ShotFolder::new(Path::new("project"), Arc::new(BrokenDisk { has_folder }));
        studio.page.change(|state| state.shot_folder = Some(folder));
        let shot = studio.viewport(budget(200_000, unbounded())).await;
        let shot = shot.unwrap().unwrap();
        assert!(is_inline(&shot));
        assert_eq!(shot.byte_length, 500_000);
    }
}

#[tokio::test(start_paused = true)]
async fn keeps_the_last_image_when_a_retry_gets_none() {
    let studio = Studio::new(|_| None);
    assert_eq!(
        studio
            .viewport(budget(1_000_000, unbounded()))
            .await
            .unwrap(),
        None
    );

    let project = tempfile::tempdir().unwrap();
    let studio = Studio::new(|stage| (stage.requests.len() == 1).then_some((1280, 720, 500_000)));
    let folder = ShotFolder::new(project.path(), Arc::new(DiskShotFiles));
    studio.page.change(|state| state.shot_folder = Some(folder));
    let shot = studio
        .viewport(budget(200_000, unbounded()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((shot.byte_length, shot.retries), (500_000, 1));
    // A bug of the original, kept: the PNG is called a JPEG, in the answer and on disk.
    assert_eq!(shot.format, ImageFormat::Jpeg);
    let ScreenshotImage::File { file_path, .. } = shot.image else {
        panic!("the image was handed over");
    };
    assert_eq!(Path::new(&file_path).extension().unwrap(), "jpg");
    assert!(fs::read(&file_path).unwrap().starts_with(b"\x89PNG"));
}

#[tokio::test(start_paused = true)]
async fn asks_for_the_plain_viewport_when_the_page_cannot_describe_itself() {
    let studio = Studio::of_lengths(&[500_000]);
    studio.stage().reading = None;
    studio
        .viewport(budget(200_000, unbounded()))
        .await
        .unwrap()
        .unwrap();
    let stage = studio.stage();
    assert_eq!(stage.requests.len(), 8);
    assert!(
        stage
            .requests
            .iter()
            .all(|request| request.get("clip").is_none())
    );
}

/// The page's own density still tells the agent how to turn a place in the image into one on the page.
#[tokio::test(start_paused = true)]
async fn takes_the_density_from_the_layout_when_there_is_no_plan() {
    let studio = Studio::of_lengths(&[100]);
    {
        let mut stage = studio.stage();
        stage.reading = None;
        stage.on_reading = Some(Box::new(|stage| {
            stage.reading = Some(page_of(1280.0, 720.0, 2.0, (1280.0, 2000.0)));
        }));
    }
    let shot = studio.viewport(unbounded()).await.unwrap().unwrap();
    assert_eq!(studio.stage().readings, 1);
    assert_near(shot.pixels_per_css_pixel, 2.0);
}

#[tokio::test(start_paused = true)]
async fn says_when_the_page_gave_no_layout() {
    let studio = Studio::of_lengths(&[100]);
    studio.stage().has_layout = false;
    let shot = studio.full_page(unbounded()).await.unwrap().unwrap();
    assert!(shot.full_page && !shot.metrics_available);
    assert_eq!(
        json!([
            shot.viewport_width,
            shot.viewport_height,
            shot.device_scale_factor
        ]),
        json!([0.0, 0.0, 1.0])
    );
}

#[tokio::test(start_paused = true)]
async fn names_the_element_it_took() {
    let studio = Studio::of_lengths(&[100]);
    let missing = studio
        .driver
        .screenshot_element(".panel", unbounded())
        .await
        .unwrap();
    assert_eq!(missing, ElementScreenshot::SelectorNotFound);
    studio.stage().element = Some([10.0, 20.0, 80.0, 40.0]);
    let shot = studio.element(unbounded()).await.unwrap().unwrap();
    let clip = shot.element_clip.unwrap();
    assert_eq!(clip.selector, ".panel");
    let bounds = CssRect {
        x: 10.0,
        y: 20.0,
        width: 80.0,
        height: 40.0,
    };
    assert_eq!(clip.bounds, bounds);

    // A turned element is cut out by the box around its corners.
    studio.stage().corners = Some(json!([50, 0, 100, 50, 50, 100, 0, 50]));
    let shot = studio.element(unbounded()).await.unwrap().unwrap();
    let around = CssRect {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    };
    assert_eq!(shot.element_clip.unwrap().bounds, around);

    // One the page gives no box for counts as not there.
    let taken = studio.stage().requests.len();
    for corners in [json!([0, 0, 10, 0, 10, 10]), Value::Null] {
        studio.stage().corners = Some(corners);
        let found = studio
            .driver
            .screenshot_element(".panel", unbounded())
            .await;
        assert_eq!(found.unwrap(), ElementScreenshot::SelectorNotFound);
    }
    assert_eq!(studio.stage().requests.len(), taken);

    // It is there, and the page sends no image.
    let studio = Studio::new(|_| None);
    studio.stage().element = Some([10.0, 20.0, 80.0, 40.0]);
    let found = studio
        .driver
        .screenshot_element(".panel", unbounded())
        .await;
    assert_eq!(found.unwrap(), ElementScreenshot::NoImage);
}

/// An image Chromium filled by repeating the pane reads as a broken page.
#[tokio::test(start_paused = true)]
async fn refuses_an_image_past_its_pane() {
    let tiled = || Studio::new(|_| Some((1600, 1001, 100)));

    // Asking for no size cannot tile, so the recorded pane size was the wrong one.
    let studio = tiled();
    let shot = studio.viewport(in_pane()).await.unwrap().unwrap();
    assert_eq!((shot.width, shot.height), (1600, 1001));
    assert_eq!(studio.stage().requests[0].get("clip"), None);
    // A page with a window of its own has no bound.
    assert!(tiled().full_page(unbounded()).await.unwrap().is_some());

    let studio = tiled();
    let refused = refusal(studio.full_page(in_pane()).await);
    assert!(studio.stage().requests[0].get("clip").is_some());
    assert!(
        refused
            .to_string()
            .contains("740x749 pixels this pane can render")
    );
    let found = refused.diagnostics;
    assert_eq!(
        (
            found.target,
            found.clipped,
            found.emulation,
            found.widget_source
        ),
        (
            RefusedTarget::FullPage,
            true,
            Emulation::Off,
            WidgetSource::Reported
        )
    );

    let studio = tiled();
    studio.stage().element = Some([0.0, 0.0, 2000.0, 3000.0]);
    let found = refusal(studio.element(in_pane()).await).diagnostics;
    assert_eq!(
        (found.target, found.clipped),
        (RefusedTarget::Element, true)
    );

    // An override asks for a size without a clip.
    let studio = tiled();
    studio.stage().reading = Some(page_of(1600.0, 1001.0, 0.4625, (3894.0, 3001.0)));
    studio.emulate(740.0, 463.0).await;
    let found = refusal(studio.viewport(in_pane()).await).diagnostics;
    assert_eq!(
        (found.target, found.clipped, found.emulation),
        (RefusedTarget::Viewport, false, Emulation::On)
    );
}

/// The planner lowers its bound to the pane as it is now. The refusal goes by the recorded one.
#[tokio::test(start_paused = true)]
async fn refuses_by_the_recorded_size() {
    let surface = GuestCaptureSurface {
        widget: Size {
            width: 2000.0,
            height: 2000.0,
        },
        current: Some(PANE.widget),
        ..PANE
    };
    for (image, is_refused) in [((1000, 1500, 100), false), ((2100, 2100, 100), true)] {
        let studio = Studio::new(move |_| Some(image));
        studio.stage().reading = Some(page_of(1600.0, 1001.0, 0.4625, (3894.0, 3001.0)));
        studio.emulate(740.0, 463.0).await;
        let result = studio.viewport(ScreenshotOptions::new(Some(surface))).await;
        if is_refused {
            refusal(result);
        } else {
            assert_eq!(result.unwrap().unwrap().width, 1000);
        }
    }
    // The pane's edge can land between two pixels.
    let studio = Studio::new(|_| Some((742, 463, 100)));
    assert!(studio.full_page(in_pane()).await.unwrap().is_some());
}

#[tokio::test(start_paused = true)]
async fn tells_a_sized_request_from_the_connection_when_the_page_says_nothing() {
    let tiled = || {
        let studio = Studio::new(|_| Some((1600, 1001, 100)));
        studio.stage().reading = None;
        studio
    };
    assert!(tiled().viewport(in_pane()).await.unwrap().is_some());

    // Chromium builds a clip of the whole page for this one.
    let studio = tiled();
    let found = refusal(studio.full_page(in_pane()).await).diagnostics;
    assert_eq!(
        (found.target, found.clipped, found.emulation),
        (RefusedTarget::FullPage, false, Emulation::Off)
    );
    let request = studio.stage().requests[0].clone();
    assert_eq!(
        (request.get("clip"), &request["captureBeyondViewport"]),
        (None, &json!(true))
    );

    // The user turns the override off while the capture runs. The request had a size all the same.
    let studio = tiled();
    studio.stage().capture_takes = 20;
    studio.emulate(740.0, 463.0).await;
    let shot = studio.driver.screenshot(false, in_pane());
    sleep(Duration::from_millis(10)).await;
    assert!(studio.driver.clear_device_metrics().await);
    let found = refusal(shot.await).diagnostics;
    assert_eq!((found.clipped, found.emulation), (false, Emulation::On));

    // With no session there is nobody to say that no override is on.
    let studio = tiled();
    studio.driver.detach();
    let _answers = studio.page.listen(Box::new(|_| ())).unwrap();
    let found = refusal(studio.viewport(in_pane()).await).diagnostics;
    assert_eq!(
        (found.clipped, found.emulation),
        (false, Emulation::Unknown)
    );
}

/// A page busy in its own code answers no read, so the call has to end by itself.
#[tokio::test(start_paused = true)]
async fn gives_all_the_reads_before_a_capture_one_limit() {
    for (silent, is_element, reading_takes) in [
        ("reading", false, 0),
        ("Page.getLayoutMetrics", false, 0),
        ("reading", true, 0),
        ("DOM.getBoxModel", true, 0),
        ("Page.getLayoutMetrics", true, 0),
        // The first answer takes 4 s and leaves 1 s for the rest.
        ("Page.getLayoutMetrics", false, 4000),
        ("DOM.getBoxModel", true, 4000),
        ("Page.getLayoutMetrics", true, 4000),
    ] {
        let studio = Studio::of_lengths(&[100]);
        {
            let mut stage = studio.stage();
            stage.silent = Some(silent);
            stage.reading_takes = reading_takes;
            stage.element = Some([0.0, 0.0, 10.0, 10.0]);
        }
        let result = if is_element {
            studio.element(unbounded()).await
        } else {
            studio.viewport(unbounded()).await
        };
        assert!(
            matches!(result, Err(DriverError::PageNotAnswering(_))),
            "{result:?}"
        );
        assert_eq!(u128::from(studio.page.at()), PAGE_READ_TIMEOUT.as_millis());
        assert!(studio.stage().requests.is_empty());
    }
}

/// The page a pane had before its zoom went from 0.74 to 1.5, and the one it lays out after. Until it is
/// drawn it keeps the first, over a 1500x1050 override that already has the second's zoom.
fn stale_page() -> Value {
    page_of(2027.0, 1419.0, 0.74, (2027.0, 1419.0))
}

fn settled_page() -> Value {
    page_of(1000.0, 700.0, 1.5, (1000.0, 700.0))
}

impl Studio {
    /// A page that trails its zoom. `picture` sees each capture, and may settle the page.
    async fn trailing(picture: impl Fn(&mut Stage) -> Option<Picture> + Send + 'static) -> Self {
        let studio = Self::new(picture);
        studio.stage().reading = Some(stale_page());
        studio.page.change(|state| state.zoom = 1.5);
        studio.emulate(1500.0, 1050.0).await;
        studio
    }

    /// Puts it in a covered window, where the hold's own frames draw it. Each one runs `draw`.
    fn cover(&self, draw: impl Fn(&mut Stage) + Send + Sync + 'static) {
        let stage = Arc::clone(&self.stage);
        self.page.change(|state| {
            state.window = Some(WindowState {
                minimized: false,
                visible: true,
            });
            state.on_draw = Some(Arc::new(move || draw(&mut stage.lock().unwrap())));
        });
    }

    /// The frames the page was asked for before the first capture's own.
    fn draws_before_capture(&self) -> usize {
        let commands = self.page.commands();
        let mut methods = commands.iter().map(|command| &command["method"]);
        let capture = methods
            .position(|method| method == "Page.captureScreenshot")
            .unwrap();
        self.page.change(|state| {
            let drawn = |frame: &&crate::fake_page::FrameCall| frame.commands_before < capture;
            state.frames.iter().filter(drawn).count()
        })
    }
}

fn sized(stage: &mut Stage) -> Option<Picture> {
    let (width, height) = stage.as_chromium_sizes_it((1500, 1050));
    Some((width, height, 100))
}

/// Taking a capture draws the page, which is when it takes its new zoom.
fn sized_and_settled(stage: &mut Stage) -> Option<Picture> {
    let picture = sized(stage);
    stage.reading = Some(settled_page());
    picture
}

#[tokio::test(start_paused = true)]
async fn draws_a_covered_page_and_waits_for_its_zoom() {
    let studio = Studio::trailing(sized).await;
    studio.cover(|stage| stage.reading = Some(settled_page()));
    let shot = studio.viewport(in_pane()).await.unwrap().unwrap();
    assert_eq!(studio.stage().requests.len(), 1);
    assert_eq!((shot.width, shot.height), (740, 518));
    assert_near(shot.viewport_width, 1000.0);

    // The same without a capture.
    let studio = Studio::trailing(sized).await;
    studio.cover(|stage| stage.reading = Some(settled_page()));
    let described = studio
        .driver
        .describe_viewport_capture(Some(PANE))
        .await
        .unwrap();
    assert_eq!(
        json!(described.image),
        json!({ "width": 740, "height": 518 })
    );
    assert_near(described.pixels_per_css_pixel, 0.74);

    // An element is measured only once the page has its zoom, because that moves it.
    let studio = Studio::trailing(sized).await;
    studio.stage().element = Some([0.0, 0.0, 2000.0, 1400.0]);
    studio.cover(|stage| {
        stage.reading = Some(settled_page());
        stage.element = Some([50.0, 20.0, 200.0, 100.0]);
    });
    let shot = studio.element(in_pane()).await.unwrap().unwrap();
    assert_eq!(studio.stage().requests.len(), 1);
    assert_near(shot.element_clip.unwrap().bounds.x, 50.0);

    // A page behind in the other direction would give a crop that nothing refuses.
    let studio = Studio::trailing(sized).await;
    studio.page.change(|state| state.zoom = 0.25);
    studio.emulate(950.0, 500.0).await;
    studio.stage().reading = Some(page_of(2054.0, 1081.0, 0.4625, (2027.0, 1419.0)));
    studio.cover(|stage| stage.reading = Some(page_of(3800.0, 2000.0, 0.25, (1000.0, 700.0))));
    studio.viewport(in_pane()).await.unwrap().unwrap();
    let stage = studio.stage();
    assert_eq!(stage.requests.len(), 1);
    assert_eq!(
        (
            stage.clip(0)["width"].as_f64(),
            stage.clip(0)["height"].as_f64()
        ),
        (Some(950.0), Some(500.0))
    );
}

#[tokio::test(start_paused = true)]
async fn waits_through_a_reading_that_fails() {
    let studio = Studio::trailing(sized).await;
    studio.cover(|_| ());
    studio.stage().on_reading = Some(Box::new(|stage| {
        stage.reading = (stage.readings != 1).then(settled_page);
    }));
    let shot = studio.viewport(in_pane()).await.unwrap().unwrap();
    assert_eq!(studio.stage().requests.len(), 1);
    assert_eq!((shot.width, shot.height), (740, 518));
}

#[tokio::test(start_paused = true)]
async fn stops_waiting_for_a_page_that_never_takes_its_zoom() {
    let studio = Studio::trailing(sized).await;
    studio.cover(|_| ());
    refusal(studio.viewport(in_pane()).await);
    // Each of the two readings waited out its own 800 ms.
    assert!(
        (1600..2000).contains(&studio.page.at()),
        "{}",
        studio.page.at()
    );
    let stage = studio.stage();
    assert_eq!(stage.requests.len(), 2);
    assert!((11..60).contains(&stage.readings_before_capture));
}

/// Leaving the hold on would keep the user's pane drawing until the page answers.
#[tokio::test(start_paused = true)]
async fn lets_go_of_a_page_that_goes_silent_during_the_wait() {
    let studio = Studio::trailing(sized).await;
    studio.cover(|_| ());
    studio.stage().on_reading = Some(Box::new(|stage| stage.silent = Some("reading")));
    let result = studio.viewport(in_pane()).await;
    assert!(matches!(result, Err(DriverError::PageNotAnswering(_))));
    assert_eq!(u128::from(studio.page.at()), PAGE_READ_TIMEOUT.as_millis());
    let drawn = studio.page.change(|state| state.frames.len());
    assert!(drawn > 0);
    sleep(PAGE_READ_TIMEOUT).await;
    assert_eq!(studio.page.change(|state| state.frames.len()), drawn);
}

#[tokio::test(start_paused = true)]
async fn reads_a_page_once_when_waiting_brings_nothing() {
    // Nothing will draw it.
    let studio = Studio::trailing(sized_and_settled).await;
    studio.viewport(in_pane()).await.unwrap();
    assert_eq!(studio.stage().readings_before_capture, 1);

    // It has its zoom, or it is no pane.
    for (reading, options) in [(settled_page(), in_pane()), (stale_page(), unbounded())] {
        let studio = Studio::trailing(sized).await;
        studio.stage().reading = Some(reading);
        studio.cover(|_| ());
        studio.viewport(options).await.unwrap();
        assert_eq!(studio.stage().readings_before_capture, 1);
        assert_eq!(studio.draws_before_capture(), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn plans_again_from_the_page_it_drew() {
    let studio = Studio::trailing(sized_and_settled).await;
    let shot = studio.viewport(in_pane()).await.unwrap().unwrap();
    {
        let stage = studio.stage();
        assert_eq!(stage.requests.len(), 2);
        let first = stage.clip(0);
        let asked_for = first["width"].as_f64().unwrap() * first["scale"].as_f64().unwrap();
        assert!(asked_for > 1400.0, "the first plan has to be past the pane");
    }
    assert_eq!((shot.width, shot.height, shot.retries), (740, 518, 0));
    assert_eq!(
        json!([
            shot.viewport_width,
            shot.viewport_height,
            shot.device_scale_factor
        ]),
        json!([1000.0, 700.0, 1.5])
    );
    assert_near(shot.pixels_per_css_pixel, 0.74);
    assert!(shot.note.unwrap().contains("1000x700"));

    // An element is measured again too, because the new zoom moved it.
    let studio = Studio::trailing(|stage| {
        let picture = sized_and_settled(stage);
        stage.element = Some([50.0, 20.0, 900.0, 600.0]);
        picture
    })
    .await;
    studio.stage().element = Some([0.0, 0.0, 2000.0, 1400.0]);
    let shot = studio.element(in_pane()).await.unwrap().unwrap();
    let stage = studio.stage();
    assert_eq!(stage.requests.len(), 2);
    let clip = ["x", "y", "width", "height"].map(|side| stage.clip(1)[side].as_f64().unwrap());
    for (found, expected) in clip.into_iter().zip([75.0, 30.0, 1350.0, 900.0]) {
        assert_near(found, expected);
    }
    assert_near(shot.element_clip.unwrap().bounds.width, 900.0);
}

/// What the refusal reports tells a wrong plan from a wrong pane.
#[tokio::test(start_paused = true)]
async fn refuses_after_the_second_plan() {
    // The page never changes.
    let studio = Studio::trailing(sized).await;
    let found = refusal(studio.viewport(in_pane()).await).diagnostics;
    assert_eq!(studio.stage().requests.len(), 2);
    assert_eq!(
        (
            found.target,
            found.clipped,
            found.emulation,
            found.overshoot,
            found.replan
        ),
        (
            RefusedTarget::Viewport,
            true,
            Emulation::On,
            Overshoot::From1_6To3,
            Replan::Same
        )
    );

    // It only scrolled, which moves the clip and changes no size.
    let studio = Studio::trailing(|stage| {
        let mut scrolled = page_of(2027.0, 1419.0, 0.74, (2027.0, 1719.0));
        scrolled["scrollY"] = json!(300);
        stage.reading = Some(scrolled);
        sized(stage)
    })
    .await;
    assert_eq!(
        refusal(studio.viewport(in_pane()).await).diagnostics.replan,
        Replan::Same
    );
    {
        let stage = studio.stage();
        assert_ne!(stage.clip(0), stage.clip(1));
    }

    // The second plan differed, and its image is the one measured.
    let studio = Studio::trailing(|stage| {
        sized_and_settled(stage);
        Some(if stage.requests.len() == 1 {
            (3000, 2000, 100)
        } else {
            (800, 518, 100)
        })
    })
    .await;
    let found = refusal(studio.viewport(in_pane()).await).diagnostics;
    assert_eq!(
        (found.overshoot, found.replan),
        (Overshoot::Under1_1, Replan::Changed)
    );
    assert_eq!(studio.stage().requests.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn refuses_on_the_first_image_when_there_is_no_second() {
    // The page cannot be read again.
    let studio = Studio::trailing(|stage| {
        stage.reading = None;
        sized(stage)
    })
    .await;
    assert_eq!(
        refusal(studio.viewport(in_pane()).await).diagnostics.replan,
        Replan::None
    );
    assert_eq!(studio.stage().requests.len(), 1);

    // It stopped answering, which is what the agent has to hear.
    let studio = Studio::trailing(|stage| {
        stage.silent = Some("reading");
        sized(stage)
    })
    .await;
    let result = studio.viewport(in_pane()).await;
    assert!(
        matches!(result, Err(DriverError::PageNotAnswering(_))),
        "{result:?}"
    );
    assert_eq!(studio.stage().requests.len(), 1);

    // The element is gone.
    let studio = Studio::trailing(|stage| {
        stage.element = None;
        sized_and_settled(stage)
    })
    .await;
    studio.stage().element = Some([0.0, 0.0, 2000.0, 1400.0]);
    let found = refusal(studio.element(in_pane()).await).diagnostics;
    assert_eq!(
        (found.target, found.replan),
        (RefusedTarget::Element, Replan::None)
    );
    assert_eq!(studio.stage().requests.len(), 1);

    // The second capture gives no image.
    let studio = Studio::trailing(|stage| {
        let picture = sized_and_settled(stage);
        picture.filter(|_| stage.requests.len() == 1)
    })
    .await;
    let found = refusal(studio.viewport(in_pane()).await).diagnostics;
    assert_eq!(
        (found.overshoot, found.replan),
        (Overshoot::From1_6To3, Replan::None)
    );
    assert_eq!(studio.stage().requests.len(), 2);

    // A request with no clip had no plan to correct.
    let studio = Studio::trailing(sized).await;
    studio.stage().reading = Some(page_of(400.0, 280.0, 1.5, (1000.0, 700.0)));
    let found = refusal(studio.viewport(in_pane()).await).diagnostics;
    assert_eq!((found.clipped, found.replan), (false, Replan::None));
    assert_eq!(studio.stage().requests.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn shrinks_from_the_second_plan() {
    let heavy = |stage: &mut Stage| {
        let (width, height, _) = sized_and_settled(stage)?;
        Some((
            width,
            height,
            if stage.requests.len() < 3 {
                500_000
            } else {
                100
            },
        ))
    };
    let studio = Studio::trailing(heavy).await;
    let shot = studio
        .viewport(budget(200_000, in_pane()))
        .await
        .unwrap()
        .unwrap();
    {
        let stage = studio.stage();
        assert_eq!(stage.requests.len(), 3);
        assert_eq!(stage.requests[2]["format"], "jpeg");
        assert_eq!(stage.clip(2), stage.clip(1));
    }
    assert_near(shot.pixels_per_css_pixel, 0.74);

    // A retry past the pane is refused with what the second plan did. There is no third.
    let studio = Studio::trailing(move |stage| {
        let picture = heavy(stage);
        if stage.requests.len() == 3 {
            Some((1600, 1000, 100))
        } else {
            picture
        }
    })
    .await;
    let found = refusal(studio.viewport(budget(200_000, in_pane())).await).diagnostics;
    assert_eq!(found.replan, Replan::Changed);
    assert_eq!(studio.stage().requests.len(), 3);
    assert_eq!(studio.page.sent("Page.getLayoutMetrics").len(), 2);
}

/// Writes a file `age` old.
fn write_aged(folder: &Path, name: &str, age: Duration) {
    let file = File::create(folder.join(name)).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// On the real disk, where a file's age comes from the file system.
#[test]
fn keeps_the_newest_hundred_of_a_day() {
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    let prune =
        |is_own: fn(&str) -> bool| prune_shots(&DiskShotFiles, Timestamp::now(), folder, is_own);

    write_aged(folder, "stale.png", DAY + Duration::from_secs(60));
    write_aged(folder, "border.png", DAY - Duration::from_secs(60));
    // Another writer's file in a folder two share.
    write_aged(folder, "other.txt", DAY * 2);
    prune(|name| name.ends_with(".png"));
    assert_eq!(names_in(folder), ["border.png", "other.txt"]);

    prune(|_| true);
    assert_eq!(names_in(folder), ["border.png"]);
    // 105 in all, the border one the oldest. A folder does not count and stays.
    fs::create_dir(folder.join("a folder")).unwrap();
    for index in 0..104_u64 {
        write_aged(
            folder,
            &format!("{index:03}.png"),
            Duration::from_secs(1000 - index),
        );
    }
    prune(|_| true);
    let left = names_in(folder);
    assert_eq!(left.len(), 101);
    assert_eq!((left[0].as_str(), left[1].as_str()), ("004.png", "005.png"));
    assert_eq!(left[100], "a folder");

    // Nothing to clear is no trouble.
    prune_shots(
        &DiskShotFiles,
        Timestamp::now(),
        &folder.join("missing"),
        |_| true,
    );
}
