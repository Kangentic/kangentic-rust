//! `src/shared/artifacts/canvas-manifest.ts`: the `canvas.json` that lists a canvas's boards.

use std::collections::HashSet;

use kangentic_shared_types::{Is, Number};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::js;
use kangentic_shared_types::text_enum;

/// The file that makes a folder a canvas.
pub const CANVAS_MANIFEST_FILE: &str = "canvas.json";
/// The page an artifact without that file opens on.
pub const PAGE_ENTRY_FILE: &str = "index.html";

pub const MAX_CANVAS_BOARDS: usize = 60;
pub const MIN_BOARD_WIDTH: u32 = 240;
pub const MAX_BOARD_WIDTH: u32 = 3840;
pub const MAX_BOARD_TITLE_LENGTH: usize = 120;
pub const MAX_BOARD_OPTIONS: usize = 12;

/// One option of a board's decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanvasBoardOption {
    pub label: String,
    /// The one the agent recommends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended: Option<Is<true>>,
    /// The one the owner picked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picked: Option<Is<true>>,
}

text_enum! {
    /// How a board is drawn. The file may also say `"real"`, which is what a board is without this.
    pub enum CanvasBoardFidelity {
        Wireframe = "wireframe",
    }
}

/// One page of a canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasBoard {
    pub file: String,
    pub title: String,
    pub width: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<CanvasBoardOption>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fidelity: Option<CanvasBoardFidelity>,
}

impl CanvasBoard {
    /// The option the owner picked, and its place.
    #[must_use]
    pub fn picked_option(&self) -> Option<(usize, &CanvasBoardOption)> {
        let mut options = self.options.iter().flatten().enumerate();
        options.find(|(_, option)| option.picked.is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasManifest {
    pub boards: Vec<CanvasBoard>,
}

/// What is wrong with a `canvas.json`, in words for the agent that wrote it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CanvasManifestError(String);

fn refuse<T>(problem: impl Into<String>) -> Result<T, CanvasManifestError> {
    Err(CanvasManifestError(problem.into()))
}

/// A board's letter by its place: A to Z, then AA.
#[must_use]
pub fn board_letter(board_index: usize) -> String {
    let mut letters = Vec::new();
    let mut remaining = Some(board_index);
    while let Some(index) = remaining {
        letters.push(char::from(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ"[index % 26]));
        remaining = (index / 26).checked_sub(1);
    }
    letters.iter().rev().collect()
}

/// An option's code: its board's letter and its place, as in `A2`.
#[must_use]
pub fn option_code(board_index: usize, option_index: usize) -> String {
    format!("{}{}", board_letter(board_index), option_index + 1)
}

/// `/^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\..*)?$/i`, by hand as `js::is_json_number` is.
fn is_windows_device_name(segment: &str) -> bool {
    let (name, extension) = segment.split_once('.').unwrap_or((segment, ""));
    let is_device = match name.as_bytes() {
        [_, _, _] => ["con", "prn", "aux", "nul"]
            .iter()
            .any(|device| name.eq_ignore_ascii_case(device)),
        [port @ .., b'0'..=b'9'] => {
            port.eq_ignore_ascii_case(b"com") || port.eq_ignore_ascii_case(b"lpt")
        }
        _ => false,
    };
    is_device && !extension.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
}

/// `/\.html?$/i`
fn is_html_file(file: &str) -> bool {
    let ends_with = |end: &str| {
        let start = file.len().checked_sub(end.len());
        start.is_some_and(|start| file.as_bytes()[start..].eq_ignore_ascii_case(end.as_bytes()))
    };
    ends_with(".htm") || ends_with(".html")
}

/// Whether a path stays inside its folder and can be written on every system.
#[must_use]
pub fn is_safe_relative_file(file: &str) -> bool {
    let is_unsafe = |character: char| r#"\:<>"|?*"#.contains(character) || character.is_control();
    if file.is_empty() || js::length(file) > 240 || file.contains(is_unsafe) {
        return false;
    }
    // A path that starts with a slash has an empty first part.
    file.split('/').all(|segment| {
        !segment.is_empty() && !segment.ends_with(['.', ' ']) && !is_windows_device_name(segment)
    })
}

/// A field that may be left out, and is `true` or `false` when it is there.
fn optional_flag(option: &Map<String, Value>, key: &str) -> Option<Option<Is<true>>> {
    match option.get(key) {
        None => Some(None),
        Some(Value::Bool(set)) => Some(set.then_some(Is)),
        Some(_) => None,
    }
}

fn read_options(
    options: &Value,
    place: &str,
) -> Result<Vec<CanvasBoardOption>, CanvasManifestError> {
    let Some(options) = options
        .as_array()
        .filter(|options| options.len() <= MAX_BOARD_OPTIONS)
    else {
        return refuse(format!(
            "{place}.options must be an array of at most {MAX_BOARD_OPTIONS} options."
        ));
    };
    let mut parsed = Vec::with_capacity(options.len());
    for (index, option) in options.iter().enumerate() {
        let label = option.get("label").and_then(Value::as_str).map(js::trim);
        let (Some(option), Some(label)) = (option.as_object(), js::filled(label)) else {
            return refuse(format!(
                "{place}.options[{index}] must have a non-empty \"label\"."
            ));
        };
        let Some(recommended) = optional_flag(option, "recommended") else {
            return refuse(format!(
                "{place}.options[{index}].recommended must be true or false."
            ));
        };
        let Some(picked) = optional_flag(option, "picked") else {
            return refuse(format!(
                "{place}.options[{index}].picked must be true or false."
            ));
        };
        parsed.push(CanvasBoardOption {
            label: label.to_owned(),
            recommended,
            picked,
        });
    }
    let more_than_one = |is_marked: fn(&CanvasBoardOption) -> bool| {
        parsed.iter().filter(|option| is_marked(option)).count() > 1
    };
    if more_than_one(|option| option.recommended.is_some()) {
        return refuse(format!(
            "{place}.options marks more than one option recommended. Mark one."
        ));
    }
    if more_than_one(|option| option.picked.is_some()) {
        return refuse(format!(
            "{place}.options marks more than one option picked. A settled board marks only the owner's pick."
        ));
    }
    Ok(parsed)
}

fn read_board(
    candidate: &Value,
    place: &str,
    seen_files: &mut HashSet<String>,
) -> Result<CanvasBoard, CanvasManifestError> {
    let Some(candidate) = candidate.as_object() else {
        return refuse(format!(
            "{place} must be an object with \"file\", \"title\" and \"width\"."
        ));
    };
    let text = |key: &str| candidate.get(key).and_then(Value::as_str);
    let is_page = |file: &&str| is_safe_relative_file(file) && is_html_file(file);
    let Some(file) = text("file").filter(is_page) else {
        return refuse(format!(
            "{place}.file must be a relative path to an .html file inside the canvas folder."
        ));
    };
    if !seen_files.insert(file.to_lowercase()) {
        return refuse(format!("{place}.file \"{file}\" is listed twice."));
    }
    let title = text("title").filter(|title| js::length(title) <= MAX_BOARD_TITLE_LENGTH);
    let Some(title) = js::filled(title.map(js::trim)) else {
        return refuse(format!(
            "{place}.title must be a non-empty string of at most {MAX_BOARD_TITLE_LENGTH} characters."
        ));
    };
    let widths = f64::from(MIN_BOARD_WIDTH)..=f64::from(MAX_BOARD_WIDTH);
    let width = candidate.get("width").and_then(Value::as_f64);
    let Some(width) = width.filter(|width| width.fract() == 0.0 && widths.contains(width)) else {
        return refuse(format!(
            "{place}.width must be a whole number of pixels from {MIN_BOARD_WIDTH} to {MAX_BOARD_WIDTH}."
        ));
    };
    let options = candidate
        .get("options")
        .map(|options| read_options(options, place))
        .transpose()?;
    let fidelity = match candidate.get("fidelity").map(Value::as_str) {
        None | Some(Some("real")) => None,
        Some(Some("wireframe")) => Some(CanvasBoardFidelity::Wireframe),
        Some(_) => {
            return refuse(format!(
                "{place}.fidelity must be \"wireframe\" or \"real\"."
            ));
        }
    };
    Ok(CanvasBoard {
        file: file.to_owned(),
        title: title.to_owned(),
        width: width.into(),
        options,
        fidelity,
    })
}

/// Checks what a `canvas.json` holds, and drops what the app does not know.
///
/// # Errors
/// On the first thing that is wrong, in words for the agent that wrote it.
pub fn validate_canvas_manifest(value: &Value) -> Result<CanvasManifest, CanvasManifestError> {
    let boards = value
        .as_object()
        .and_then(|manifest| manifest.get("boards"));
    let Some(boards) = boards.and_then(Value::as_array) else {
        return refuse(format!(
            "{CANVAS_MANIFEST_FILE} must be an object with a \"boards\" array."
        ));
    };
    if boards.is_empty() {
        return refuse(format!(
            "{CANVAS_MANIFEST_FILE} lists no boards. Add at least one."
        ));
    }
    if boards.len() > MAX_CANVAS_BOARDS {
        return refuse(format!(
            "{CANVAS_MANIFEST_FILE} lists {} boards; a canvas holds at most {MAX_CANVAS_BOARDS}.",
            boards.len()
        ));
    }
    let mut seen_files = HashSet::new();
    let boards = boards.iter().enumerate();
    let boards = boards
        .map(|(index, board)| read_board(board, &format!("boards[{index}]"), &mut seen_files));
    Ok(CanvasManifest {
        boards: boards.collect::<Result<_, _>>()?,
    })
}

/// Reads the text of a `canvas.json`, with or without a byte order mark.
///
/// # Errors
/// When it is not JSON, and as [`validate_canvas_manifest`] does.
pub fn parse_canvas_manifest(text: &str) -> Result<CanvasManifest, CanvasManifestError> {
    match js::parse_json(text.strip_prefix('\u{feff}').unwrap_or(text)) {
        Some(value) => validate_canvas_manifest(&value),
        None => refuse(format!("{CANVAS_MANIFEST_FILE} is not valid JSON.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js::Pattern;
    use kangentic_port_fixtures::load;
    use proptest::prelude::*;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(5_000))]

        #[test]
        fn knows_a_device_name_as_the_pattern_does(
            segment in "(con|PRN|Aux|nUl|com|LPT|Com|c)[0-9é]{0,2}[.]{0,2}[a.\n\u{2028}]{0,2}",
        ) {
            static DEVICE_NAME: Pattern =
                Pattern::with_flags(r"^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\..*)?$", "i");
            prop_assert_eq!(is_windows_device_name(&segment), DEVICE_NAME.matches(&segment));
        }

        #[test]
        fn knows_a_page_as_the_pattern_does(file in "[aé]?[.]?[hH]?[tT]?[mM]?[lL]?[\nL.]?") {
            static HTML_FILE: Pattern = Pattern::with_flags(r"\.html?$", "i");
            prop_assert_eq!(is_html_file(&file), HTML_FILE.matches(&file));
        }
    }

    #[test]
    fn has_the_same_constants() {
        for case in load(CRATE, "canvas-constants") {
            case.assert_returns(&json!([
                CANVAS_MANIFEST_FILE,
                PAGE_ENTRY_FILE,
                MAX_CANVAS_BOARDS,
                MIN_BOARD_WIDTH,
                MAX_BOARD_WIDTH,
                MAX_BOARD_TITLE_LENGTH,
                MAX_BOARD_OPTIONS,
            ]));
        }
    }

    #[test]
    fn reads_a_manifest() {
        for case in load(CRATE, "parse-canvas-manifest") {
            let answer = match parse_canvas_manifest(&case.argument::<String>(0)) {
                Ok(manifest) => {
                    let picked = manifest.boards.iter().map(|board| {
                        let picked = board.picked_option();
                        picked.map(|(index, option)| json!({ "option": option, "index": index }))
                    });
                    json!({ "picked": picked.collect::<Vec<_>>(), "manifest": manifest })
                }
                Err(error) => json!({ "error": error.to_string() }),
            };
            case.assert_returns(&answer);
        }
    }

    #[test]
    fn numbers_boards_and_options() {
        for case in load(CRATE, "option-code") {
            let (board, option) = (case.argument(0), case.argument(1));
            case.assert_returns(&(board_letter(board), option_code(board, option)));
        }
    }

    #[test]
    fn knows_a_safe_path() {
        for case in load(CRATE, "is-safe-relative-file") {
            case.assert_returns(&is_safe_relative_file(&case.argument::<String>(0)));
        }
    }
}
