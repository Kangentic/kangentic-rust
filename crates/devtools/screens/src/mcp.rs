//! `src/devtools/mcp/`: the `kangentic_devtools_*` tools, which an agent inspects a running preview with.
//!
//! Each asks the inspection server of one preview. The original also has `kangentic_devtools_react_query`, and
//! a `rootSelector` for `kangentic_devtools_react_tree`. Both go from an element of the page to the component
//! that drew it, which Dioxus tells nobody, so neither is here.
//!
//! The original reaches any preview an agent names. Here one outside the port's test projects is refused, because
//! it can be the app its owner works in.

mod answers;
pub mod bridge;
mod definitions;

use std::sync::Arc;

use futures_util::future::BoxFuture;
use kangentic_agent_mcp_http::tools::browser_capture_file::{CapturePrefix, Captures};
use kangentic_agent_mcp_http::{ToolError, Toolbox};
use kangentic_browser_cdp::{FileReason, ImageFormat, Screenshot, ScreenshotImage};
use kangentic_devtools::preview::instances::{Previews, ProjectWorktrees};
use kangentic_mcp_server::ToolResult;
use kangentic_run_guard::RunGuard;
use kangentic_shared_domain::js::stringify_pretty;
use serde_json::{Map, Value, json};

use self::bridge::{Answered, Bridge, BridgeServers};

/// `enumerateWorktrees()`: every project, with its worktrees.
pub type FindWorktrees =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>> + Send + Sync>;

/// What the tools of one caller work with.
#[derive(Clone)]
pub struct PreviewToolParts {
    pub previews: Previews,
    pub servers: Arc<dyn BridgeServers>,
    pub worktrees: FindWorktrees,
    /// Says which previews an agent may name.
    pub guard: RunGuard,
    /// The folder of the project in the caller's own address.
    pub project_path: String,
    pub captures: Captures,
}

/// `registerDevtoolsMcpTools(server, resolver, captureCopyDirectory)`
pub fn register_devtools_mcp_tools(tools: &mut Toolbox, parts: PreviewToolParts) {
    let listing = parts.clone();
    tools.add(definitions::list_instances(), move |_| {
        let parts = listing.clone();
        async move { Ok(parts.list_instances().await) }
    });
    for tool in definitions::all() {
        let (parts, request) = (parts.clone(), Arc::new(tool.request));
        tools.add(tool.definition, move |call| {
            let (parts, request) = (parts.clone(), Arc::clone(&request));
            async move {
                let bridge = Bridge {
                    previews: &parts.previews,
                    servers: &*parts.servers,
                    guard: &parts.guard,
                    project_path: &parts.project_path,
                };
                let answered = bridge.call(&request, &call.arguments).await;
                match request.picture {
                    Some(prefix) => parts.with_copy(answered, prefix).await,
                    None => Ok(answers::tool_result(&answered)),
                }
            }
        });
    }
}

impl PreviewToolParts {
    async fn list_instances(&self) -> ToolResult {
        match (self.worktrees)().await {
            Ok(projects) => {
                let instances = self.previews.all(projects).await;
                ToolResult::text(stringify_pretty(&json!(instances)))
            }
            Err(error) => {
                let failure = json!({ "kind": "enumerate-failed", "detail": error.to_string() });
                ToolResult::error(stringify_pretty(&failure))
            }
        }
    }

    /// The screenshot, also in a file the caller may open.
    async fn with_copy(
        &self,
        mut answered: Answered,
        prefix: CapturePrefix,
    ) -> Result<ToolResult, ToolError> {
        let copy = match &answered.result {
            // The original looks for the copy first, and stops there for a caller on this computer.
            Ok(Value::Null) => return Err(answers::null_has_no("mode")),
            Ok(Value::Object(shot)) => {
                self.captures
                    .copy_screenshot(prefix, &picture_of(shot))
                    .await?
            }
            _ => None,
        };
        if let (Some(copy), Ok(Value::Object(shot))) = (&copy, &mut answered.result)
            && shot.get("mode") != Some(&"inline".into())
        {
            shot.insert("filePath".to_owned(), copy.file_path.as_str().into());
            shot.insert("fileUri".to_owned(), copy.file_uri.as_str().into());
        }
        answers::screenshot_tool_result(&answered, copy.as_ref())
    }
}

/// What copying a screenshot reads of it: the picture and its format.
fn picture_of(shot: &Map<String, Value>) -> Screenshot {
    let text = |name: &str| {
        let value = shot.get(name).and_then(Value::as_str);
        value.unwrap_or_default().to_owned()
    };
    let image = if text("mode") == "inline" {
        ScreenshotImage::Inline {
            base64: text("base64"),
        }
    } else {
        ScreenshotImage::File {
            file_path: text("filePath"),
            file_uri: text("fileUri"),
            reason: FileReason::OverInlineCeiling,
        }
    };
    Screenshot {
        image,
        format: if text("format") == "jpeg" {
            ImageFormat::Jpeg
        } else {
            ImageFormat::Png
        },
        byte_length: 0,
        width: 0,
        height: 0,
        viewport_width: 0.0,
        viewport_height: 0.0,
        device_scale_factor: 1.0,
        pixels_per_css_pixel: 1.0,
        metrics_available: false,
        scale: 1.0,
        full_page: false,
        element_clip: None,
        retries: 0,
        note: None,
    }
}
