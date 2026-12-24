//! The canvas the owner starts from nothing.

use kangentic_shared_content::artifacts::canvas_manifest::CANVAS_MANIFEST_FILE;

use crate::store::ArtifactFileInput;

pub const BLANK_CANVAS_NAME: &str = "Untitled canvas";
const BOARD_FILE: &str = "board-1.html";
const MANIFEST: &str = r#"{
  "boards": [
    {
      "file": "board-1.html",
      "title": "Board 1",
      "width": 1280
    }
  ]
}"#;
const BOARD: &str = r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>Board 1</title>
<style>html, body { margin: 0; background: #ffffff; } body { height: 800px; }</style>
</html>
"#;

/// The files of a canvas with one empty board.
#[must_use]
pub fn blank_canvas_files() -> Vec<ArtifactFileInput> {
    vec![
        ArtifactFileInput::bytes(CANVAS_MANIFEST_FILE, MANIFEST),
        ArtifactFileInput::bytes(BOARD_FILE, BOARD),
    ]
}
