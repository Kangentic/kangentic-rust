//! The frames of a page, scripts in them, and the page's pixels, over the developer tools protocol.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use crate::pictures::picture::RgbaPicture;
use async_trait::async_trait;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use futures_util::future::join_all;
use kangentic_browser_cdp::Page;
use serde_json::{Value, json};

use crate::error::{Result, failed};
use crate::page::live_page::PageFrame;
use crate::pictures::picture_size::PictureCrop;
use crate::{blocking, lock};

/// Every element of a document that can hold a frame, in the page's order. The browser is not asked for the tree
/// of the document, because its answer is as deep as the page, and one that is too deep cannot be read.
const FRAME_ELEMENTS_SCRIPT: &str = "(() => {
  const found = [];
  const look = (root) => {
    for (const element of root.querySelectorAll('*')) {
      if (element.matches('iframe, frame, object, embed')) found.push(element);
      if (element.shadowRoot) look(element.shadowRoot);
    }
  };
  look(document);
  return found;
})()";

/// The page's own session.
const PAGE: &str = "";

/// The connection to a page whose developer tools are open, shared by its frames.
pub struct PageFrames {
    page: Arc<dyn Page>,
    /// The sessions of the frames that have a process of their own, by the frame's id.
    sessions: Mutex<HashMap<String, String>>,
}

/// Where the browser runs a frame's scripts.
#[derive(Clone)]
enum Place {
    /// It is the first document of a session.
    First { session: String },
    /// It shares a process, and so a session, with the frame around it. Another document in the frame is another
    /// place, so the frame has to be listed again after it goes somewhere.
    Within { session: String, document: i64 },
    /// It went away while it was listed.
    Gone,
}

struct Frame {
    frames: Arc<PageFrames>,
    id: String,
    url: String,
    place: Place,
}

impl PageFrames {
    #[must_use]
    pub fn new(page: Arc<dyn Page>) -> Arc<Self> {
        Arc::new(Self {
            page,
            sessions: Mutex::default(),
        })
    }

    /// The page's own document. `url` is where the page is.
    #[must_use]
    pub fn main(self: &Arc<Self>, url: String) -> Arc<dyn PageFrame> {
        Arc::new(Frame {
            frames: Arc::clone(self),
            id: String::new(),
            url,
            place: Place::First {
                session: PAGE.to_owned(),
            },
        })
    }

    /// `webContents.getTitle()`
    pub async fn title(&self) -> String {
        let answer = self.send(PAGE, "Target.getTargetInfo", json!({})).await;
        let info = answer.unwrap_or_default();
        text(&info["targetInfo"]["title"])
    }

    /// `webContents.capturePage(part)`: as many pixels as the page has on its display.
    ///
    /// # Errors
    /// When the page gives no picture.
    pub async fn capture(&self, part: Option<PictureCrop>) -> Result<RgbaPicture> {
        let mut params = json!({ "format": "png" });
        if let Some(PictureCrop {
            x,
            y,
            width,
            height,
        }) = part
        {
            // The part is counted from the corner of the view, and the browser counts from that of the document.
            let layout = self.send(PAGE, "Page.getLayoutMetrics", json!({})).await?;
            let scrolled = |axis: &str| {
                layout["cssVisualViewport"][axis]
                    .as_f64()
                    .unwrap_or_default()
            };
            params["clip"] = json!({
                "x": x + scrolled("pageX"),
                "y": y + scrolled("pageY"),
                "width": width,
                "height": height,
                "scale": 1,
            });
        }
        let mut answer = self.send(PAGE, "Page.captureScreenshot", params).await?;
        let picture = answer["data"].take();
        blocking(move || {
            let png = BASE64_STANDARD.decode(picture.as_str().unwrap_or_default());
            read_png(&png.map_err(|error| failed(&error.to_string()))?)
        })
        .await
    }

    async fn send(&self, session: &str, method: &str, params: Value) -> Result<Value> {
        let answer = self.page.send(session, method, Some(params)).await;
        answer.map_err(|refused| failed(&refused.message))
    }

    /// Runs a script and gives what the protocol says of its value.
    async fn run(&self, place: &Place, script: &str, by_value: bool) -> Result<Value> {
        let mut answer = match place {
            Place::First { session } => {
                let params = json!({ "expression": script, "awaitPromise": true, "returnByValue": by_value });
                self.send(session, "Runtime.evaluate", params).await?
            }
            Place::Within { session, document } => {
                let node = json!({ "backendNodeId": document });
                let node = self.send(session, "DOM.resolveNode", node).await?;
                let document = &node["object"]["objectId"];
                // Only a call can be told which document it runs in. Each script of this crate is one expression.
                let params = json!({
                    "objectId": document,
                    "functionDeclaration": format!("function () {{ return (\n{script}\n); }}"),
                    "awaitPromise": true,
                    "returnByValue": by_value,
                });
                let answer = self.send(session, "Runtime.callFunctionOn", params).await;
                let used = json!({ "objectId": document });
                // One that is not released goes with its page.
                drop(self.page.send(session, "Runtime.releaseObject", Some(used)));
                answer?
            }
            Place::Gone => return Err(failed("The frame went away")),
        };
        let details = &answer["exceptionDetails"];
        if !details.is_null() {
            let reason = details["exception"]["description"].as_str();
            let reason = reason.or_else(|| details["text"].as_str());
            return Err(failed(reason.unwrap_or("The script failed")));
        }
        Ok(answer["result"].take())
    }

    /// The frames directly in the document at `place`.
    async fn below(self: &Arc<Self>, place: &Place) -> Result<Vec<Arc<dyn PageFrame>>> {
        let session = match place {
            Place::First { session } | Place::Within { session, .. } => session,
            Place::Gone => return Err(failed("The frame went away")),
        };
        let list = self.run(place, FRAME_ELEMENTS_SCRIPT, false).await?;
        let list = &list["objectId"];
        let params = json!({ "objectId": list, "ownProperties": true });
        let elements = self.send(session, "Runtime.getProperties", params).await?;
        // They come in the order of the list, and its length comes with them.
        let elements = elements["result"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let elements: Vec<String> = elements
            .iter()
            .map(|element| text(&element["value"]["objectId"]))
            .filter(|element| !element.is_empty())
            .collect();
        let found = join_all(
            elements
                .iter()
                .map(|element| self.held_by(session, element)),
        )
        .await;
        for object in elements
            .iter()
            .map(|element| json!(element))
            .chain([list.clone()])
        {
            let used = json!({ "objectId": object });
            // One that is not released goes with its page.
            drop(self.page.send(session, "Runtime.releaseObject", Some(used)));
        }
        Ok(found.into_iter().flatten().collect())
    }

    /// The frame in an element. `None` when it holds none, or left the page.
    async fn held_by(self: &Arc<Self>, session: &str, element: &str) -> Option<Arc<dyn PageFrame>> {
        let params = json!({ "objectId": element });
        let answer = self.send(session, "DOM.describeNode", params).await.ok()?;
        let node = &answer["node"];
        let id = node["frameId"].as_str()?.to_owned();
        let (url, place) = match node["contentDocument"]["backendNodeId"].as_i64() {
            Some(document) => {
                let session = session.to_owned();
                let url = text(&node["contentDocument"]["documentURL"]);
                (url, Place::Within { session, document })
            }
            None => tokio::join!(self.url_of(&id), self.session_of(&id)),
        };
        Some(Arc::new(Frame {
            frames: Arc::clone(self),
            id,
            url,
            place,
        }))
    }

    /// The browser knows this itself, so a frame that is busy holds nothing up. Empty until its page answers.
    async fn url_of(&self, frame: &str) -> String {
        let params = json!({ "targetId": frame });
        let answer = self.send(PAGE, "Target.getTargetInfo", params).await;
        text(&answer.unwrap_or_default()["targetInfo"]["url"])
    }

    /// The session of a frame with a process of its own.
    async fn session_of(&self, frame: &str) -> Place {
        if let Some(session) = lock(&self.sessions).get(frame).cloned() {
            return Place::First { session };
        }
        let params = json!({ "targetId": frame, "flatten": true });
        let answer = self.send(PAGE, "Target.attachToTarget", params).await;
        let session = text(&answer.unwrap_or_default()["sessionId"]);
        if session.is_empty() {
            return Place::Gone;
        }
        lock(&self.sessions).insert(frame.to_owned(), session.clone());
        Place::First { session }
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
        let mut result = self.frames.run(&self.place, script, true).await?;
        Ok(result["value"].take())
    }

    async fn children(&self) -> Result<Vec<Arc<dyn PageFrame>>> {
        self.frames.below(&self.place).await
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn read_png(bytes: &[u8]) -> Result<RgbaPicture> {
    let broken = |error: png::DecodingError| failed(&error.to_string());
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(broken)?;
    let length = reader.output_buffer_size();
    let mut rgba = vec![0; length.ok_or_else(|| failed("The picture is too large"))?];
    let info = reader.next_frame(&mut rgba).map_err(broken)?;
    rgba.truncate(info.buffer_size());
    if info.color_type != png::ColorType::Rgba {
        return Err(failed("The browser drew a picture without colors"));
    }
    Ok(RgbaPicture {
        width: info.width,
        height: info.height,
        rgba,
    })
}
