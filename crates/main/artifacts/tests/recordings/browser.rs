//! What the adapter asks of a browser that a test scripts. `examples/page_check` tries it on a real one.

use std::future::ready;
use std::sync::{Arc, Mutex};

use kangentic_artifacts::browser::{DriverFiles, PageFrames};
use kangentic_artifacts::live_page::PageFiles;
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
