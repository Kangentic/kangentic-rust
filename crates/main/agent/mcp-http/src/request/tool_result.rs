//! `tool-result.ts`: what a browser tool answers, as text for the agent and as data for its client.

use kangentic_browser_cdp::{ImageFormat, Screenshot, ScreenshotImage};
use kangentic_browser_sessions::drive::pane_driver::DriveRefusal;
use kangentic_mcp_server::{Content, ResourceLink, ToolResult};
use kangentic_shared_domain::js::{stringify_pretty, to_fixed};
use kangentic_shared_types::ValueLocation;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::tools::browser_capture_file::CaptureCopy;

const LARGEST_EXACT_WHOLE: f64 = 9_007_199_254_740_992.0;

/// `value` with every whole number written without a decimal point, as JavaScript writes it.
pub(crate) fn as_json(value: &impl Serialize) -> Value {
    let mut json = json!(value);
    write_whole_numbers(&mut json);
    json
}

fn write_whole_numbers(value: &mut Value) {
    match value {
        Value::Number(number) if number.is_f64() => {
            let float = number.as_f64().unwrap_or_default();
            if float.fract() == 0.0 && float.abs() <= LARGEST_EXACT_WHOLE {
                *value = Value::from(float as i64);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(write_whole_numbers),
        Value::Object(members) => members.values_mut().for_each(write_whole_numbers),
        _ => {}
    }
}

/// Why a call did not do its work.
#[must_use]
pub fn error_tool_result(refusal: &DriveRefusal) -> ToolResult {
    let mut error = json!({ "kind": refusal.kind, "detail": refusal.detail });
    if let Some(total) = refusal.total {
        error["total"] = as_json(&total);
    }
    if let Some(candidates) = &refusal.candidates {
        error["candidates"] = as_json(candidates);
    }
    ToolResult {
        structured: Some(Map::from_iter([("error".to_owned(), error.clone())])),
        ..ToolResult::error(stringify_pretty(&error))
    }
}

/// Adds what the driver says to the agent, to the text and to the data, so that whoever reads either one sees it. It
/// has a name of its own, because several tools answer with a `note` about what they found.
#[must_use]
pub fn with_driver_note(mut result: ToolResult, note: Option<&str>) -> ToolResult {
    let Some(note) = note else {
        return result;
    };
    result.content.push(Content::Text(note.to_owned()));
    if let Some(structured) = &mut result.structured {
        structured.insert("pageControlNote".to_owned(), note.into());
    }
    result
}

/// What a call found or did.
#[must_use]
pub fn driver_tool_result(data: &impl Serialize) -> ToolResult {
    let data = as_json(data);
    let text = match &data {
        Value::String(text) => text.clone(),
        other => stringify_pretty(other),
    };
    ToolResult {
        structured: match data {
            Value::Object(members) => Some(members),
            Value::Array(_) => Some(Map::from_iter([("items".to_owned(), data)])),
            _ => None,
        },
        ..ToolResult::text(text)
    }
}

fn format_bytes(bytes: usize) -> String {
    let bytes = bytes as f64;
    if bytes < 1024.0 {
        format!("{bytes}B")
    } else if bytes < 1024.0 * 1024.0 {
        format!("{}KB", to_fixed(bytes / 1024.0, 1))
    } else {
        format!("{}MB", to_fixed(bytes / (1024.0 * 1024.0), 2))
    }
}

#[cfg(test)]
#[test]
fn writes_a_size_as_the_original_does() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "file-sizes") {
        case.assert_returns(&format_bytes(case.argument(0)));
    }
}

/// A screenshot, and for one in a file, where that file is.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenshotAnswer {
    pub shot: Screenshot,
    /// The computer the file is on. A file nobody said this of is on this one.
    pub location: Option<ValueLocation>,
    /// The file on this computer, when the one the agent reads is on a host.
    pub local_file_path: Option<String>,
}

impl From<Screenshot> for ScreenshotAnswer {
    fn from(shot: Screenshot) -> Self {
        Self {
            shot,
            location: None,
            local_file_path: None,
        }
    }
}

/// What the agent reads of a screenshot beside where it is, in this order.
const SHOT_FACTS: [&str; 13] = [
    "format",
    "byteLength",
    "width",
    "height",
    "viewportWidth",
    "viewportHeight",
    "metricsAvailable",
    "deviceScaleFactor",
    "pixelsPerCssPixel",
    "scale",
    "fullPage",
    "elementClip",
    "retries",
];

/// `inline_copy` is the file that has the same picture as an answer with the picture in it.
#[must_use]
pub fn screenshot_tool_result(
    answer: ScreenshotAnswer,
    inline_copy: Option<&CaptureCopy>,
) -> ToolResult {
    let mut shot = answer.shot;
    let mime_type = match shot.format {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
    };
    let picture = match &mut shot.image {
        ScreenshotImage::Inline { base64 } => Some(std::mem::take(base64)),
        ScreenshotImage::File { .. } => None,
    };
    let mut facts = as_json(&shot);
    let mut meta = Map::new();
    let mode = if picture.is_some() { "inline" } else { "file" };
    meta.insert("mode".to_owned(), mode.into());
    for name in SHOT_FACTS {
        meta.insert(name.to_owned(), facts[name].take());
    }
    if let Some(note) = shot.note.as_ref().filter(|note| !note.is_empty()) {
        meta.insert("note".to_owned(), note.as_str().into());
    }
    let first = match (picture, &shot.image) {
        (
            None,
            ScreenshotImage::File {
                file_path,
                file_uri,
                ..
            },
        ) => {
            for name in ["filePath", "fileUri", "reason"] {
                meta.insert(name.to_owned(), facts[name].take());
            }
            let location = answer.location.unwrap_or(ValueLocation::Local);
            meta.insert("location".to_owned(), json!(location));
            if let Some(path) = answer.local_file_path.filter(|path| !path.is_empty()) {
                meta.insert("localFilePath".to_owned(), path.into());
            }
            let name = file_path.rsplit(['\\', '/']).next().unwrap_or_default();
            let summary = format!(
                "Screenshot persisted to {file_path} ({}, {}x{}, {}). Use Read to view.",
                format_bytes(shot.byte_length),
                shot.width,
                shot.height,
                meta["format"].as_str().unwrap_or_default(),
            );
            Content::Link(ResourceLink {
                uri: file_uri.clone(),
                name: if name.is_empty() { "screenshot" } else { name }.to_owned(),
                title: None,
                description: Some(summary),
                mime_type: Some(mime_type.to_owned()),
            })
        }
        (picture, _) => {
            if let Some(copy) = inline_copy {
                meta.insert("filePath".to_owned(), copy.file_path.as_str().into());
                meta.insert("location".to_owned(), json!(ValueLocation::Local));
            }
            Content::Image {
                data: picture.unwrap_or_default(),
                mime_type: mime_type.to_owned(),
            }
        }
    };
    let meta = Value::Object(meta);
    let text = stringify_pretty(&meta);
    ToolResult {
        content: vec![first, Content::Text(text)],
        ..driver_tool_result(&meta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(result: &ToolResult) -> &str {
        match result.content.last() {
            Some(Content::Text(text)) => text,
            other => panic!("{other:?}"),
        }
    }

    /// `toStructuredContent`: an object as it is, a list under `items`, and nothing for a bare text,
    /// which is read as it is and not quoted.
    #[test]
    fn gives_a_text_as_it_is_and_a_list_under_items() {
        let said = driver_tool_result(&"two\nlines");
        assert_eq!(text_of(&said), "two\nlines");
        assert!(said.structured.is_none());
        let listed = driver_tool_result(&[1, 2]);
        assert_eq!(text_of(&listed), "[\n  1,\n  2\n]");
        assert_eq!(json!(listed.structured), json!({ "items": [1, 2] }));
    }

    #[test]
    fn says_the_drivers_note_in_the_text_and_in_the_data() {
        const NOTE: &str = "The user has this page.";
        let found = json!({ "requests": [], "note": "about the data" });
        let told = with_driver_note(driver_tool_result(&found), Some(NOTE));
        assert_eq!(text_of(&told), NOTE);
        assert_eq!(
            json!(told.structured),
            json!({ "requests": [], "note": "about the data", "pageControlNote": NOTE })
        );
        let plain = with_driver_note(driver_tool_result(&"plain"), Some(NOTE));
        assert_eq!((plain.content.len(), text_of(&plain)), (2, NOTE));
        assert!(plain.structured.is_none());
        let refused = error_tool_result(&DriveRefusal::new("no-history", "Nothing there."));
        let refused = with_driver_note(refused, Some(NOTE));
        assert_eq!(text_of(&refused), NOTE);
        assert_eq!(refused.is_error, Some(true));
        let untold = with_driver_note(driver_tool_result(&found), None);
        assert_eq!(json!(untold.structured), found);
        assert_eq!(untold.content.len(), 1);
    }

    /// Why a picture is smaller than the page reaches the agent, and an empty note does not.
    #[test]
    fn says_why_a_picture_is_smaller_than_the_page() {
        let noted = |note: &str| {
            let shot = Screenshot {
                image: ScreenshotImage::Inline {
                    base64: "AAAA".to_owned(),
                },
                format: ImageFormat::Png,
                byte_length: 3,
                width: 1,
                height: 1,
                viewport_width: 2.0,
                viewport_height: 2.0,
                device_scale_factor: 1.0,
                pixels_per_css_pixel: 0.5,
                metrics_available: true,
                scale: 0.5,
                full_page: false,
                element_clip: None,
                retries: 0,
                note: Some(note.to_owned()),
            };
            json!(screenshot_tool_result(shot.into(), None).structured)
        };
        assert_eq!(noted("Shrunk.")["note"], json!("Shrunk."));
        assert_eq!(noted("").get("note"), None);
    }
}
