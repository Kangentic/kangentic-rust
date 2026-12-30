//! The changed files of these cases, as the core tells them, and the pictures in them as base64.
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

/// 40 by 60 pixels with a light block. 135 bytes.
pub const BEFORE_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAACgAAAA8CAYAAAAUufjgAAAATklEQVR42u3VOQEAMAzEsIDIUP64jksLo58G79pc3WOeXAECAgICXghMsiVAQEBAwFeAXgwICAgICAgICAgICAgICAgICAgICAgI+AFwAf9AaeNRFUGBAAAAAElFTkSuQmCC";
/// 40 by 80 pixels. The block is 4 lower, and there is a green strip below. 158 bytes.
pub const AFTER_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAACgAAABQCAYAAABrjzfBAAAAZUlEQVR42u3VIREAIBAAQUIgSIUkFBm/C2TA8Ayz4vy6K7W29XIFEBAQEBAQEPAYGBEpAQICAgL+AvRiQEBAQEBAQEBAQEBAQEBAQEBAQEDALOCYPSVAQEDAV4BOAggICAgIeK0NdGQuLrRnD0gAAAAASUVORK5CYII=";
/// The very pixels of `BEFORE_PNG`, packed in another way.
pub const BEFORE_PNG_REENCODED: &str = "iVBORw0KGgoAAAANSUhEUgAAACgAAAA8CAYAAAAUufjgAAAAoklEQVR4Ae3UMQrAIBBEUQ9hkfufa+9isFiwsDGf4Ba/EANhcPMc0np/RuXVKg83Z3NAekMKKkgFaN4O/iIYEePG2n3M9opvDDfPdEAqr6CC2QEq8TWf56+7v5kTzVUun7eC+bLC7oD0FhRUkArQvB1UkArQvB1UkArQvB1UkArQvB1UkArQvB1UkArQvB1UkArQvB1UkArQvB1UkArQfPkOvv9AaeOMSrvdAAAAAElFTkSuQmCC";
/// 30 by 30 pixels.
pub const ADDED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAB4AAAAeCAYAAAA7MK6iAAAANUlEQVR42u3PoQ0AMAwEsQz2+ytbpeoEZSkxOnhyJT2dzHbrx/S2iImJiYmJiYmJiYmJiZ89Sdzl5oWz0ucAAAAASUVORK5CYII=";
/// 24 by 16 pixels in one color each, and as many bytes in both.
pub const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAABgAAAAQCAYAAAAMJL+VAAAAHklEQVR42mO4o6b2n5aYYdSCUQtGLRi1YNSCoWABAJ4XOq4/QWw3AAAAAElFTkSuQmCC";
pub const BLUE_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAABgAAAAQCAYAAAAMJL+VAAAAHklEQVR42mNQTX79n5aYYdSCUQtGLRi1YNSCoWABALQ0qy6W7PxsAAAAAElFTkSuQmCC";
/// 100 by 100 pixels in one light color.
pub const PLAIN_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAGQAAABkCAYAAABw4pVUAAAApklEQVR42u3RQREAAAjDsPlXOwdgg+PyqIEmbUd3iglABASIgAARECACAsQIIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIEBMACIgQAQEiIB8bwGX3s6dqLGwJgAAAABJRU5ErkJggg==";
/// The same with 2 by 2 red ones in its middle.
pub const SPECK_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAGQAAABkCAYAAABw4pVUAAAAsElEQVR42u3UUQkAMAxDwaqpf0ETEQcbTEWh9/EM5CCV5GpOZQQgAgJEQIAICBABAWIIIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIAICRECACAgQAQEiIAICROtATvcPCBAgLktAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRAgAiIgAARECACAkRA1vQAFYLH/V0wKbEAAAAASUVORK5CYII=";

const SVG_BEFORE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><rect width="64" height="64" fill="#1f2a1d"/></svg>
"##;
/// The same with a circle.
const SVG_AFTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><rect width="64" height="64" fill="#1f2a1d"/><circle cx="50" cy="50" r="7" fill="#f87171"/></svg>
"##;
/// 25 million pixels, which is more than the app compares.
const HUGE_SVG_BEFORE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="5000" height="5000" viewBox="0 0 5000 5000"><rect width="5000" height="5000" fill="#1f2a1d"/></svg>
"##;
const HUGE_SVG_AFTER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="5000" height="5000" viewBox="0 0 5000 5000"><rect width="5000" height="5000" fill="#1f2a1d"/><circle cx="2500" cy="2500" r="400" fill="#f87171"/></svg>
"##;

pub fn bytes_of(base64: &str) -> Vec<u8> {
    BASE64_STANDARD.decode(base64).expect("it is base64")
}

pub fn base64_of(text: &str) -> String {
    BASE64_STANDARD.encode(text)
}

/// A changed PNG, from `BEFORE_PNG` to `AFTER_PNG` where `other` does not say something else.
pub fn png(path: &str, other: Value) -> Value {
    let mut file = json!({
        "path": path, "status": "M", "binary": true,
        "originalImageBase64": BEFORE_PNG, "modifiedImageBase64": AFTER_PNG,
    });
    if let (Some(file), Value::Object(other)) = (file.as_object_mut(), other) {
        file.extend(other);
    }
    file
}

/// A changed PNG with nothing special about it.
pub fn usual_png(path: &str) -> Value {
    png(path, json!({}))
}

/// A PNG that is new.
pub fn added_png(path: &str) -> Value {
    json!({ "path": path, "status": "U", "binary": true, "modifiedImageBase64": ADDED_PNG })
}

fn changed_svg(path: &str, is_binary: bool, original: &str, modified: &str) -> Value {
    json!({
        "path": path, "status": "M", "binary": is_binary, "language": "xml",
        "original": original, "modified": modified,
    })
}

pub fn svg(path: &str) -> Value {
    changed_svg(path, false, SVG_BEFORE, SVG_AFTER)
}

/// One that git takes for binary, so that it opens as a picture.
pub fn binary_svg(path: &str) -> Value {
    changed_svg(path, true, SVG_BEFORE, SVG_AFTER)
}

pub fn emptied_svg(path: &str) -> Value {
    changed_svg(path, false, SVG_BEFORE, "")
}

pub fn huge_svg(path: &str) -> Value {
    changed_svg(path, true, HUGE_SVG_BEFORE, HUGE_SVG_AFTER)
}

pub fn code(path: &str, original: &str, modified: &str) -> Value {
    json!({
        "path": path, "status": "M", "binary": false, "language": "typescript",
        "original": original, "modified": modified,
    })
}
