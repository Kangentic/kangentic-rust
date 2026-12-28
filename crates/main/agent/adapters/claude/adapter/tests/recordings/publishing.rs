//! What puts an artifact on claude.ai.

use std::sync::{Arc, Mutex};

use kangentic_agent_claude::claude::artifact_publishing::ClaudeArtifactPublishing;
use kangentic_agent_claude::claude::design_canvas::*;
use kangentic_agent_common::agent::artifact_publishing::*;
use kangentic_shared_types::LocalArtifactPublishedForm;
use serde::Deserialize;
use serde_json::json;

use crate::fake_disk::RECORDED_AT_MS;
use crate::{FakeClock, assert_constant, each_case};

fn publishing() -> ClaudeArtifactPublishing {
    ClaudeArtifactPublishing::new(Arc::new(FakeClock(Mutex::new(RECORDED_AT_MS))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Board {
    title: String,
    width: f64,
    height: f64,
    root_attributes: Vec<HtmlAttribute>,
    body_attributes: Vec<HtmlAttribute>,
    root_font_size: String,
    body_background: Option<String>,
    plain_white: bool,
    css: String,
    html: String,
    files: Vec<(String, String)>,
}

impl From<Board> for FlatBoard {
    fn from(board: Board) -> Self {
        let file = |(path, text): (String, String)| PublishFile {
            path,
            bytes: text.into_bytes(),
        };
        Self {
            title: board.title,
            width: board.width,
            height: board.height,
            root_attributes: board.root_attributes,
            body_attributes: board.body_attributes,
            root_font_size: board.root_font_size,
            body_background: board.body_background,
            plain_white: board.plain_white,
            css: board.css,
            html: board.html,
            files: board.files.into_iter().map(file).collect(),
        }
    }
}

#[test]
fn writes_a_canvas() {
    each_case("board-sheet", |case| {
        case.assert_returns(&board_sheet(&case.argument::<String>(0)));
    });
    each_case("design-canvas", |case| {
        let boards = case.argument::<Vec<Board>>(1).into_iter().map(Into::into);
        let boards: Vec<FlatBoard> = boards.collect();
        let files = publishing().canvas_files(&case.argument::<String>(0), &boards);
        let text = |file: PublishFile| (file.path, String::from_utf8(file.bytes).unwrap());
        case.assert_returns(&files.map(|files| files.into_iter().map(text).collect::<Vec<_>>()));
    });
}

/// `count` boards, and beside the first one a picture of each size.
fn canvas(count: usize, pictures: &[usize]) -> Option<Vec<PublishFile>> {
    let board = FlatBoard {
        title: "Cart".to_owned(),
        width: 800.0,
        height: 600.0,
        root_attributes: Vec::new(),
        body_attributes: Vec::new(),
        root_font_size: "16px".to_owned(),
        body_background: None,
        plain_white: true,
        css: String::new(),
        html: String::new(),
        files: Vec::new(),
    };
    let mut boards = vec![board; count];
    let pictures = pictures
        .iter()
        .enumerate()
        .map(|(index, size)| PublishFile {
            path: format!("files/{index}.png"),
            bytes: vec![0; *size],
        });
    boards[0].files = pictures.collect();
    design_canvas_files("C", &boards, RECORDED_AT_MS)
}

/// From `design-canvas.test.ts`. Not recorded, because the files would be as large as the limits.
#[test]
fn a_canvas_keeps_to_what_an_upload_holds() {
    assert_eq!(canvas(511, &[]).unwrap().len(), 512);
    assert_eq!(canvas(512, &[]), None);
    assert_eq!(canvas(510, &[1]).unwrap().len(), 512);
    assert_eq!(canvas(510, &[1, 1]), None);
    let files = canvas(1, &[1]).unwrap();
    assert_eq!(files[0].path, DESIGN_CANVAS_INDEX);
    let room = DESIGN_UPLOAD_BYTES - files[0].bytes.len();
    assert!(canvas(1, &[room]).is_some());
    assert_eq!(canvas(1, &[room + 1]), None);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Previous {
    url: String,
    removed_files: Vec<String>,
}

#[derive(Deserialize)]
struct File {
    path: String,
    bytes: u64,
}

#[derive(Deserialize)]
struct Input {
    form: LocalArtifactPublishedForm,
    folder: String,
    title: String,
    files: Vec<File>,
    previous: Option<Previous>,
}

impl From<Input> for PublishCallsInput {
    fn from(input: Input) -> Self {
        let files = input.files.into_iter();
        Self {
            form: input.form,
            folder: input.folder,
            title: input.title,
            files: files
                .map(|File { path, bytes }| WrittenFile { path, bytes })
                .collect(),
            previous: input.previous.map(|previous| PreviousPublish {
                url: previous.url,
                removed_files: previous.removed_files,
            }),
        }
    }
}

#[test]
fn tells_the_agent_each_call() {
    let publishing = publishing();
    assert!(publishing.has_canvas());
    let limits = json!({ "fileBytes": publishing.limits().file_bytes });
    assert_constant("publish-tool", &json!([publishing.tool(), limits]));
    each_case("publish-calls", |case| {
        let calls = publishing.calls(&case.argument::<Input>(0).into());
        case.assert_returns(&json!({
            "lines": calls.lines,
            "resultsToUpdate": calls.results_to_update,
            "resultsToCreate": calls.results_to_create,
        }));
    });
}
