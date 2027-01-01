//! What the adapter asks of a browser that a test scripts. `examples/page_check` of `crates/main/browser/app-window` tries it on a real one.

use std::future::ready;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use kangentic_artifacts::page::browser::{DriverFiles, PageFrames};
use kangentic_artifacts::page::live_page::PageFiles;
use kangentic_artifacts::pictures::picture_size::PictureCrop;
use kangentic_browser_cdp::{
    CommandError, DevTools, EventListener, FrameOptions, FrameReply, Host, Page, Reply,
    Subscription, Surface, WindowState,
};
use serde_json::{Value, json};

type Answers = Box<dyn Fn(&str, &str, &Value) -> Result<Value, &'static str> + Send + Sync>;

/// Answers each command, and keeps what it was asked.
struct ScriptedPage {
    answers: Answers,
    asked: Mutex<Vec<String>>,
}

impl ScriptedPage {
    fn new(
        answers: impl Fn(&str, &str, &Value) -> Result<Value, &'static str> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            answers: Box::new(answers),
            asked: Mutex::default(),
        })
    }

    fn times(&self, method: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|asked| *asked == method).count()
    }
}

impl DevTools for ScriptedPage {
    fn send(&self, session: &str, method: &str, params: Option<Value>) -> Reply {
        self.asked.lock().unwrap().push(method.to_owned());
        let answer = (self.answers)(session, method, &params.unwrap_or_default());
        Box::pin(ready(answer.map_err(CommandError::new)))
    }
    fn listen(&self, _listener: EventListener) -> Result<Subscription, CommandError> {
        Err(CommandError::new("the adapter listens to nothing"))
    }
}

impl Surface for ScriptedPage {
    fn is_destroyed(&self) -> bool {
        false
    }
    fn window(&self) -> Option<WindowState> {
        None
    }
    fn take_frame(&self, _options: FrameOptions) -> FrameReply {
        Box::pin(ready(()))
    }
}

impl Page for ScriptedPage {
    fn host(&self) -> Option<Arc<dyn Host>> {
        None
    }
    fn zoom_factor(&self) -> f64 {
        1.0
    }
    fn is_loading_main_frame(&self) -> Result<bool, CommandError> {
        Ok(false)
    }
    fn on_document_commit(&self, _listener: Box<dyn Fn() + Send + Sync>) -> Subscription {
        Subscription::new(())
    }
}

/// A page with one frame in a process of its own.
fn with_one_frame(is_there: bool) -> Arc<ScriptedPage> {
    ScriptedPage::new(move |session, method, _| match method {
        "Runtime.evaluate" if session == "own" => {
            Ok(json!({ "result": { "value": "in the frame" } }))
        }
        "Runtime.evaluate" => Ok(json!({ "result": { "objectId": "list" } })),
        "Runtime.getProperties" => Ok(json!({ "result": [
            { "name": "0", "value": { "objectId": "element" } },
            { "name": "1", "value": { "objectId": "empty" } },
            { "name": "length", "value": { "value": 2 } },
        ] })),
        "DOM.describeNode" => Ok(json!({ "node": { "frameId": "frame" } })),
        "Target.getTargetInfo" => {
            Ok(json!({ "targetInfo": { "url": "https://example.com/#part" } }))
        }
        "Target.attachToTarget" if is_there => Ok(json!({ "sessionId": "own" })),
        "Runtime.releaseObject" => Ok(json!({})),
        _ => Err("No target with given id found"),
    })
}

#[tokio::test]
async fn attaches_to_a_frame_once() {
    let page = with_one_frame(true);
    let main = PageFrames::new(page.clone()).main("https://example.com/".to_owned());
    for _ in 0..2 {
        let frames = main.children().await.unwrap();
        assert_eq!(frames[0].id(), "frame");
        assert_eq!(frames[0].url(), "https://example.com/#part");
        assert_eq!(frames[0].evaluate("1").await.unwrap(), "in the frame");
    }
    assert_eq!(page.times("Target.attachToTarget"), 1);
    // The list and its two elements, each time.
    assert_eq!(page.times("Runtime.releaseObject"), 6);
}

#[tokio::test]
async fn a_frame_that_went_away_answers_with_an_error() {
    let main = PageFrames::new(with_one_frame(false)).main(String::new());
    let frames = main.children().await.unwrap();
    let error = frames[0].evaluate("1").await.unwrap_err();
    assert_eq!(error.to_string(), "The frame went away");
    assert!(frames[0].children().await.is_err());
}

/// A site whose file comes in two pieces.
fn with_a_file(status: u16) -> Arc<ScriptedPage> {
    let piece = Mutex::new(0);
    ScriptedPage::new(move |_, method, params| match method {
        "Target.getTargetInfo" => Ok(json!({ "targetInfo": { "targetId": "main" } })),
        "Network.loadNetworkResource" => {
            assert_eq!(params["frameId"], "main");
            assert_eq!(params["options"]["includeCredentials"], true);
            Ok(json!({ "resource": {
                "success": status == 200,
                "httpStatusCode": status,
                "headers": { "CONTENT-type": "text/css" },
                "stream": "1",
            } }))
        }
        "IO.read" => {
            let mut piece = piece.lock().unwrap();
            *piece += 1;
            Ok(match *piece {
                1 => json!({ "data": "YWI=", "base64Encoded": true, "eof": false }),
                2 => json!({ "data": "c", "eof": false }),
                _ => json!({ "data": "", "eof": true }),
            })
        }
        "IO.close" => Ok(json!({})),
        _ => Err("not asked for by this test"),
    })
}

#[tokio::test]
async fn a_file_is_read_to_its_end_and_closed_once() {
    let page = with_a_file(200);
    let files = DriverFiles::new(page.clone());
    let mut answer = files.fetch("https://example.com/a.css").await.unwrap();
    assert!(answer.ok);
    assert_eq!(answer.content_type.as_deref(), Some("text/css"));
    assert_eq!(answer.content_length, None);
    let mut bytes = Vec::new();
    while let Some(piece) = answer.body.next().await.unwrap() {
        bytes.extend(piece);
    }
    assert_eq!(bytes, b"abc");
    drop(answer);
    assert_eq!(page.times("IO.close"), 1);
}

#[tokio::test]
async fn a_file_nobody_reads_is_closed_too() {
    let page = with_a_file(404);
    let answer = DriverFiles::new(page.clone())
        .fetch("https://example.com/a.css")
        .await;
    assert!(!answer.unwrap().ok);
    assert_eq!(page.times("IO.close"), 1);
    assert_eq!(page.times("IO.read"), 0);
}

fn png_of(color: png::ColorType, pixels: &[u8]) -> String {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
    BASE64_STANDARD.encode(bytes)
}

/// A page scrolled 7 to the right and 100 down, whose picture is `data`. It keeps what the capture was asked with.
fn with_picture(data: String) -> (Arc<ScriptedPage>, Arc<Mutex<Vec<Value>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    let page = ScriptedPage::new(move |_, method, params| match method {
        "Page.getLayoutMetrics" => {
            Ok(json!({ "cssVisualViewport": { "pageX": 7.0, "pageY": 100.0 } }))
        }
        "Page.captureScreenshot" => {
            kept.lock().unwrap().push(params.clone());
            Ok(json!({ "data": data.clone() }))
        }
        _ => Err("not asked for by this test"),
    });
    (page, asked)
}

#[tokio::test]
async fn a_part_of_a_page_is_pictured_where_the_user_scrolled_to() {
    let (page, asked) = with_picture(png_of(png::ColorType::Rgb, &[1, 2, 3, 4, 5, 6]));
    let frames = PageFrames::new(page);
    let whole = frames.capture(None).await.unwrap();
    assert_eq!((whole.width, whole.height), (2, 1));
    assert_eq!(whole.rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
    let part = PictureCrop {
        x: 1.0,
        y: 2.0,
        width: 30.0,
        height: 40.0,
    };
    frames.capture(Some(part)).await.unwrap();
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0], json!({ "format": "png" }));
    assert_eq!(
        asked[1]["clip"],
        json!({ "x": 8.0, "y": 102.0, "width": 30.0, "height": 40.0, "scale": 1 })
    );
}

#[tokio::test]
async fn a_picture_that_cannot_be_read_is_an_error() {
    let gray = png_of(png::ColorType::Grayscale, &[1, 2]);
    let error = PageFrames::new(with_picture(gray).0).capture(None).await;
    assert_eq!(
        error.err().unwrap().to_string(),
        "The browser drew a picture without colors"
    );
    for broken in ["not base64 !", "bm90IGEgcGljdHVyZQ=="] {
        let page = with_picture(broken.to_owned()).0;
        let pictured = PageFrames::new(page).capture(None).await;
        assert!(pictured.is_err(), "{broken}");
    }
}

#[tokio::test]
async fn a_page_names_itself_and_has_no_name_when_it_does_not_answer() {
    let page = ScriptedPage::new(|_, method, _| match method {
        "Target.getTargetInfo" => Ok(json!({ "targetInfo": { "title": "Pricing" } })),
        _ => Err("not asked for by this test"),
    });
    assert_eq!(PageFrames::new(page).title().await, "Pricing");
    let gone = ScriptedPage::new(|_, _, _| Err("gone"));
    assert_eq!(PageFrames::new(gone).title().await, "");
}

#[tokio::test]
async fn a_frame_that_shares_its_process_runs_a_script_in_its_own_document() {
    let page = ScriptedPage::new(|_, method, params| match method {
        "Runtime.evaluate" => Ok(json!({ "result": { "objectId": "list" } })),
        "Runtime.getProperties" => Ok(json!({ "result": [
            { "name": "0", "value": { "objectId": "element" } },
        ] })),
        "DOM.describeNode" => Ok(json!({ "node": {
            "frameId": "near",
            "contentDocument": { "backendNodeId": 7, "documentURL": "about:srcdoc" },
        } })),
        "DOM.resolveNode" => {
            assert_eq!(params["backendNodeId"], 7);
            Ok(json!({ "object": { "objectId": "document" } }))
        }
        "Runtime.callFunctionOn" => {
            assert_eq!(params["objectId"], "document");
            let script = params["functionDeclaration"].as_str().unwrap();
            if script.contains("refused") {
                return Err("Cannot find context");
            }
            assert!(script.contains("document.title"), "{script}");
            Ok(json!({ "result": { "value": "near" } }))
        }
        "Runtime.releaseObject" => Ok(json!({})),
        _ => Err("not asked for by this test"),
    });
    let main = PageFrames::new(page.clone()).main(String::new());
    let frames = main.children().await.unwrap();
    assert_eq!(frames[0].url(), "about:srcdoc");
    assert_eq!(frames[0].evaluate("document.title").await.unwrap(), "near");
    let released = page.times("Runtime.releaseObject");
    let error = frames[0].evaluate("refused").await.unwrap_err();
    assert_eq!(error.to_string(), "Cannot find context");
    // The document is let go of when the call failed too.
    assert_eq!(page.times("Runtime.releaseObject"), released + 1);
    assert_eq!(page.times("Target.attachToTarget"), 0);
}

#[tokio::test]
async fn a_script_that_throws_tells_why() {
    let throws = [
        (
            json!({ "text": "Uncaught", "exception": { "description": "Error: no list" } }),
            "Error: no list",
        ),
        (json!({ "text": "Uncaught" }), "Uncaught"),
        (json!({}), "The script failed"),
    ];
    for (details, told) in throws {
        let page = ScriptedPage::new(move |_, _, _| Ok(json!({ "exceptionDetails": details })));
        let main = PageFrames::new(page).main(String::new());
        let error = main.evaluate("list()").await.unwrap_err();
        assert_eq!(error.to_string(), told);
    }
}

#[tokio::test]
async fn a_file_that_arrives_garbled_is_an_error() {
    let page = ScriptedPage::new(|_, method, _| match method {
        "Target.getTargetInfo" => Ok(json!({ "targetInfo": { "targetId": "main" } })),
        "Network.loadNetworkResource" => Ok(json!({ "resource": {
            "success": true, "httpStatusCode": 200, "stream": "1",
        } })),
        "IO.read" => Ok(json!({ "data": "not base64 !", "base64Encoded": true, "eof": true })),
        "IO.close" => Ok(json!({})),
        _ => Err("not asked for by this test"),
    });
    let files = DriverFiles::new(page);
    let mut answer = files.fetch("https://example.com/a.css").await.unwrap();
    assert!(answer.body.next().await.is_err());
}
