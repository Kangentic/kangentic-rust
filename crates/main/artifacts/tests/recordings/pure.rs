//! The functions that only work something out.

use kangentic_agent_common::Platform;
use kangentic_artifacts::canvas::blank_canvas::blank_canvas_files;
use kangentic_artifacts::canvas::canvas_manifest_file::{
    allowed_board_width, canvas_manifest_file, listed_boards, wireframe_boards_of,
};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::host::FOLDER_SCRIPT;
use kangentic_artifacts::files::{ArtifactCopySource, is_abandoned_staging, is_inside_root};
use kangentic_artifacts::page::markup_lines::markup_lines;
use kangentic_artifacts::pictures::picture_size::{StillPurpose, crop_on_page, picture_size};
use kangentic_artifacts::store::{ArtifactFileInput, check_version_files};
use kangentic_shared_content::artifacts::canvas_manifest::CanvasManifest;
use kangentic_shared_types::ValueLocation;
use serde_json::json;

use super::support::load;

fn text_of(file: &ArtifactFileInput) -> [String; 2] {
    let bytes = file.as_bytes().unwrap();
    [
        file.path.clone(),
        String::from_utf8_lossy(bytes).into_owned(),
    ]
}

#[test]
fn a_path_is_inside_its_root() {
    for case in load("inside-root") {
        let (root, candidate): (String, String) = (case.argument(0), case.argument(1));
        // By the rules of Windows both get the drive of the working folder, and only Windows has one. Without it the
        // way to this one is `..ra`, which looks like a name inside. Node on Linux answers the same.
        if candidate == "/ra" && !cfg!(windows) {
            assert!(!is_inside_root(Platform::Linux, &root, &candidate));
            continue;
        }
        let inside = |platform| is_inside_root(platform, &root, &candidate);
        case.assert_returns(&[inside(Platform::Windows), inside(Platform::Linux)]);
    }
}

#[test]
fn a_staging_folder_is_abandoned_after_a_day() {
    for case in load("abandoned-staging") {
        case.assert_returns(&is_abandoned_staging(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
}

#[test]
fn markup_is_broken_into_lines() {
    for case in load("markup-lines") {
        case.assert_returns(&markup_lines(&case.argument::<String>(0)));
    }
}

#[test]
fn a_new_canvas_has_one_empty_board() {
    for case in load("blank-canvas") {
        let files = blank_canvas_files();
        case.assert_returns(&files.iter().map(text_of).collect::<Vec<_>>());
    }
}

#[test]
fn a_canvas_lists_its_boards() {
    for case in load("canvas-boards") {
        let text: Option<String> = case.argument(0);
        let boards = listed_boards(text.as_deref().map(str::as_bytes));
        let wireframes = wireframe_boards_of(&boards);
        let wireframes: Vec<_> = wireframes
            .iter()
            .map(|board| json!({ "index": board.index, "title": board.title }))
            .collect();
        let manifest = CanvasManifest {
            boards: boards.clone(),
        };
        let file = canvas_manifest_file(&manifest).unwrap();
        case.assert_returns(
            &json!({ "boards": boards, "wireframes": wireframes, "file": text_of(&file) }),
        );
    }
}

#[test]
fn a_board_width_is_kept_in_range() {
    for case in load("board-width") {
        case.assert_returns(&allowed_board_width(case.argument(0)));
    }
}

#[test]
fn a_picture_has_the_size_of_its_purpose() {
    for case in load("picture-size") {
        let purpose = match case.argument::<String>(0).as_str() {
            "card" => StillPurpose::Card,
            "board" => StillPurpose::Board,
            _ => StillPurpose::Copy,
        };
        case.assert_returns(&picture_size(purpose, case.argument(1), case.argument(2)));
    }
}

#[test]
fn a_crop_stays_on_its_page() {
    for case in load("crop-on-page") {
        case.assert_returns(&crop_on_page(case.argument(0), case.argument(1)));
    }
}

#[test]
fn the_host_script_is_the_originals() {
    for case in load("host-folder-script") {
        case.assert_returns(&FOLDER_SCRIPT);
    }
}

#[test]
fn a_save_is_a_page_or_a_canvas_within_its_limits() {
    for case in load("version-files") {
        let files: Vec<(String, Option<usize>)> = case.argument(0);
        let files: Vec<ArtifactFileInput> = files
            .into_iter()
            .map(|(path, size)| match size {
                None => {
                    let source = ArtifactCopySource::new(ValueLocation::Local, "/x".to_owned(), 1);
                    ArtifactFileInput::copy_from(path, source)
                }
                Some(_) if path == "canvas.json" => {
                    ArtifactFileInput::bytes(path, r#"{"boards":[]}"#)
                }
                Some(size) => ArtifactFileInput::bytes(path, vec![0; size]),
            })
            .collect();
        let kind: Result<_> = check_version_files(&files);
        case.assert_result(&kind);
    }
}
