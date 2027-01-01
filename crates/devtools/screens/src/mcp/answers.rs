//! What the server of a preview answered, as text for the agent and as data for its client.

use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::tools::browser_capture_file::CaptureCopy;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_mcp_server::{Content, ResourceLink, ToolResult};
use kangentic_shared_domain::js::{stringify_pretty, to_fixed};
use kangentic_shared_types::ValueLocation;
use serde_json::{Map, Value, json};

use super::bridge::{Answered, BridgeError, Timing, in_words};

const TIMING: &str = "_timing";

fn failed(error: &BridgeError, timing: Timing) -> ToolResult {
    ToolResult {
        structured: Some(Map::from_iter([
            ("error".to_owned(), json!(error)),
            (TIMING.to_owned(), json!(timing)),
        ])),
        ..ToolResult::error(stringify_pretty(&json!(error)))
    }
}

pub(super) fn tool_result(answered: &Answered) -> ToolResult {
    let data = match &answered.result {
        Ok(data) => data,
        Err(error) => return failed(error, answered.timing),
    };
    let text = match data {
        Value::String(text) => text.clone(),
        data => stringify_pretty(data),
    };
    let mut structured = match data {
        Value::Object(members) => members.clone(),
        Value::Array(_) => Map::from_iter([("items".to_owned(), data.clone())]),
        _ => Map::new(),
    };
    structured.insert(TIMING.to_owned(), json!(answered.timing));
    ToolResult {
        structured: Some(structured),
        ..ToolResult::text(text)
    }
}

fn format_bytes(bytes: f64) -> String {
    if bytes < 1024.0 {
        format!("{bytes}B")
    } else if bytes < 1024.0 * 1024.0 {
        format!("{}KB", to_fixed(bytes / 1024.0, 1))
    } else {
        format!("{}MB", to_fixed(bytes / (1024.0 * 1024.0), 2))
    }
}

/// What the agent reads of a screenshot beside where it is, in this order.
const SHOT_FACTS: [&str; 11] = [
    "format",
    "byteLength",
    "width",
    "height",
    "viewportWidth",
    "viewportHeight",
    "deviceScaleFactor",
    "scale",
    "fullPage",
    "elementClip",
    "retries",
];

/// The error of the original for an answer of `null`, in the words of V8.
pub(super) fn null_has_no(member: &str) -> ToolError {
    let message = format!("Cannot read properties of null (reading '{member}')");
    ToolError(Caught::named("TypeError", &message))
}

/// `inline_copy` is the file that has the same picture as an answer with the picture in it.
///
/// # Errors
/// For an answer of `null`.
pub(super) fn screenshot_tool_result(
    answered: &Answered,
    inline_copy: Option<&CaptureCopy>,
) -> Result<ToolResult, ToolError> {
    let no_facts = Map::new();
    let shot = match &answered.result {
        Err(_) => return Ok(tool_result(answered)),
        Ok(Value::Null) => return Err(null_has_no("format")),
        Ok(Value::Object(shot)) => shot,
        // As in the original, a picture without anything in it.
        Ok(_) => &no_facts,
    };
    let text = |name: &str| shot.get(name).and_then(Value::as_str);
    let in_words = |name: &str| {
        shot.get(name)
            .map_or_else(|| "undefined".to_owned(), in_words)
    };
    let mime_type = if text("format") == Some("jpeg") {
        "image/jpeg"
    } else {
        "image/png"
    }
    .to_owned();
    let mut meta = Map::new();
    let copy_facts = |meta: &mut Map<String, Value>, names: &[&str]| {
        for name in names {
            if let Some(value) = shot.get(*name) {
                meta.insert((*name).to_owned(), value.clone());
            }
        }
    };
    copy_facts(&mut meta, &SHOT_FACTS);
    meta.insert(TIMING.to_owned(), json!(answered.timing));
    let first = if text("mode") == Some("file") {
        meta.insert("mode".to_owned(), "file".into());
        copy_facts(&mut meta, &["filePath", "fileUri", "reason"]);
        let size = match shot.get("byteLength") {
            Some(Value::Null) => "nullB".to_owned(),
            size => format_bytes(size.and_then(Value::as_f64).unwrap_or(f64::NAN)),
        };
        let summary = format!(
            "Screenshot persisted to {} ({}, {}x{}, {}). Reason: {}. Use Read to view.",
            in_words("filePath"),
            size,
            in_words("width"),
            in_words("height"),
            in_words("format"),
            text("reason").unwrap_or("over-inline-ceiling"),
        );
        let name = text("filePath").and_then(|path| path.rsplit(['\\', '/']).next());
        let name = name.filter(|name| !name.is_empty()).unwrap_or("screenshot");
        Content::Link(ResourceLink {
            uri: text("fileUri").unwrap_or_default().to_owned(),
            name: name.to_owned(),
            title: None,
            description: Some(summary),
            mime_type: Some(mime_type),
        })
    } else {
        meta.insert("mode".to_owned(), "inline".into());
        if let Some(copy) = inline_copy {
            meta.insert("filePath".to_owned(), copy.file_path.as_str().into());
            meta.insert("location".to_owned(), json!(ValueLocation::Local));
        }
        Content::Image {
            data: text("base64").unwrap_or_default().to_owned(),
            mime_type,
        }
    };
    let facts = stringify_pretty(&Value::Object(meta.clone()));
    Ok(ToolResult {
        content: vec![first, Content::Text(facts)],
        structured: Some(meta),
        ..ToolResult::default()
    })
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::{Case, load};
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct Recorded {
        #[serde(default)]
        data: Value,
        error: Option<BridgeError>,
        #[serde(rename = "_timing")]
        timing: Timing,
    }

    fn answered(case: &Case) -> Answered {
        let recorded: Recorded = case.argument(0);
        Answered {
            result: recorded.error.map_or(Ok(recorded.data), Err),
            timing: recorded.timing,
        }
    }

    /// The answer as the client gets it.
    fn sent(result: ToolResult) -> Value {
        let content = result.content.iter().map(|content| match content {
            Content::Text(text) => json!({ "type": "text", "text": text }),
            Content::Image { data, mime_type } => {
                json!({ "type": "image", "data": data, "mimeType": mime_type })
            }
            Content::Link(link) => json!({
                "type": "resource_link",
                "uri": link.uri,
                "mimeType": link.mime_type,
                "name": link.name,
                "description": link.description,
            }),
        });
        let mut sent = json!({ "content": content.collect::<Vec<_>>() });
        if let Some(structured) = result.structured {
            sent["structuredContent"] = structured.into();
        }
        if let Some(is_error) = result.is_error {
            sent["isError"] = is_error.into();
        }
        sent
    }

    #[test]
    fn answers_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "preview-tool-result") {
            case.assert_returns(&sent(tool_result(&answered(&case))));
        }
    }

    #[test]
    fn answers_with_a_screenshot_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "preview-screenshot-result") {
            let copy = case.argument::<Option<Value>>(1).map(|copy| CaptureCopy {
                file_path: copy["filePath"].as_str().unwrap().to_owned(),
                file_uri: copy["fileUri"].as_str().unwrap().to_owned(),
            });
            case.assert_result(&screenshot_tool_result(&answered(&case), copy.as_ref()).map(sent));
        }
    }

    #[test]
    fn writes_a_size_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "preview-file-sizes") {
            case.assert_returns(&format_bytes(case.argument(0)));
        }
    }
}
