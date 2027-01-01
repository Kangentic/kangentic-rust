//! Files a page's browser fetches with the page's cookies: `webContents.session.fetch(address)`.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use kangentic_browser_cdp::Page;
use serde_json::{Value, json};

use crate::error::{Result, failed};
use crate::page::live_page::{FileAnswer, FileBody, PageFiles};

const PIECE_BYTES: u32 = 1024 * 1024;

/// The files of a page whose developer tools are open. It keeps the page for as long as it is there.
pub struct DriverFiles {
    page: Arc<dyn Page>,
}

impl DriverFiles {
    #[must_use]
    pub const fn new(page: Arc<dyn Page>) -> Self {
        Self { page }
    }
}

async fn send(page: &dyn Page, method: &str, params: Value) -> Result<Value> {
    let answer = page.send("", method, Some(params)).await;
    answer.map_err(|refused| failed(&refused.message))
}

#[async_trait]
impl PageFiles for DriverFiles {
    /// Unlike the original's, it answers once the whole file has come. So one that is dropped before that is
    /// still fetched to its end.
    async fn fetch(&self, address: &str) -> Result<FileAnswer> {
        let info = send(&*self.page, "Target.getTargetInfo", json!({})).await?;
        let params = json!({
            // The id of a page is that of its first frame.
            "frameId": info["targetInfo"]["targetId"],
            "url": address,
            "options": { "disableCache": false, "includeCredentials": true },
        });
        let mut answer = send(&*self.page, "Network.loadNetworkResource", params).await?;
        let resource = answer["resource"].take();
        let Some(status) = resource["httpStatusCode"].as_f64() else {
            let reason = resource["netErrorName"].as_str();
            return Err(failed(reason.unwrap_or("The file did not load")));
        };
        let header = |name: &str| {
            let headers = resource["headers"].as_object()?;
            let mut headers = headers.iter();
            let (_, value) = headers.find(|(header, _)| header.eq_ignore_ascii_case(name))?;
            value.as_str().map(str::to_owned)
        };
        Ok(FileAnswer {
            ok: (200.0..300.0).contains(&status),
            content_length: header("content-length"),
            content_type: header("content-type"),
            body: Box::new(DriverBody {
                page: Arc::clone(&self.page),
                stream: resource["stream"].as_str().map(str::to_owned),
            }),
        })
    }
}

/// A file the browser holds until it is closed.
struct DriverBody {
    page: Arc<dyn Page>,
    /// `None` once it was read to its end.
    stream: Option<String>,
}

impl DriverBody {
    fn close(&mut self) {
        if let Some(stream) = self.stream.take() {
            let params = json!({ "handle": stream });
            // It goes out at the call. A page that is gone has let go of the file by itself.
            drop(self.page.send("", "IO.close", Some(params)));
        }
    }
}

impl Drop for DriverBody {
    fn drop(&mut self) {
        self.close();
    }
}

#[async_trait]
impl FileBody for DriverBody {
    async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        while let Some(stream) = &self.stream {
            let params = json!({ "handle": stream, "size": PIECE_BYTES });
            let piece = send(&*self.page, "IO.read", params).await?;
            let data = piece["data"].as_str().unwrap_or_default();
            let bytes = if piece["base64Encoded"] == true {
                let decoded = BASE64_STANDARD.decode(data);
                decoded.map_err(|error| failed(&error.to_string()))?
            } else {
                data.as_bytes().to_vec()
            };
            if piece["eof"] == true {
                self.close();
            }
            if !bytes.is_empty() {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }
}
