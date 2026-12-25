//! The parts that draw nothing, against recordings of the originals.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_artifact_viewer::bridge::messages::{git, pop_out};
use kangentic_core_link::Failure;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::pop_out::{CHANGES_FILE_SEED_MAX_CHARS, PopOutChangesFileSeed};
use kangentic_shared_types::{
    ChangesFileGroup, GitDiffFileEntry, GitDiffRange, GitDiffScope, GitDiffStatus, GitFileContentInput,
    GitFileContentResult, GitFileImageInputKnownFingerprints, GitImageContentResult, OrUnknown,
    PopOutChangesFileParams, ThemeMode,
};
use kangentic_ui_changes::changes_pick_diff::{
    LinePick, PickLineChange, align_diff_lines, build_pick_diff, pick_label,
};
use kangentic_ui_changes::changes_scope::{LiveChangesScope, scope_for_group, staging_paths, to_live_scope};
use kangentic_ui_changes::diff_content::{
    DiffContentCache, DiffReads, ImageCompareMode, ImageDecoder, changes_file_seed_from,
    diff_content_from_seed, diff_content_image_bytes, diff_scope_key, empty_diff_text, fetch_diff_content,
    fetch_document_image, image_compare_state, is_same_diff_content, trim_image_cache,
};
use kangentic_ui_changes::diff_render_options::{select_diff_algorithm_options, viewer_theme};
use kangentic_ui_changes::diff_viewer_snapshot::{
    DiffViewerSnapshotState, SideReads, ViewerReads, snapshot_diff_viewer,
};
use kangentic_ui_changes::file_status::file_status_config;
use kangentic_ui_changes::line_pick::{LINE_HEIGHT, change_of_zone, line_in_zone, pick_between};
use kangentic_ui_changes::markdown_preview_highlight::language_for_fence;
use kangentic_ui_changes::open_file_window::open_changes_file_window;
use kangentic_ui_diff_editor::compare::Algorithm;
use kangentic_ui_diff_editor::page::Side;
use kangentic_ui_diff_editor::ranges::LineRange;
use kangentic_ui_diff_editor::tokens::{Language, Theme};
use kangentic_ui_kit::icon::{ARROW_RIGHT, COPY, FILE_QUESTION_MARK, IconData, MINUS, PENCIL, PLUS};
use kangentic_ui_kit::link::{Core, FakeCore};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::open::{DiffContent, DiffImageContent, DiffImageSide};
use kangentic_ui_stores_board::pop_out::app::DiffContentScope;
use serde::Deserialize;
use serde_json::{Value, json};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn side_of(name: &str) -> Side {
    match name {
        "original" => Side::Original,
        _ => Side::Modified,
    }
}

#[derive(Deserialize)]
struct RecordedPick {
    side: String,
    start: usize,
    end: usize,
}

impl From<RecordedPick> for LinePick {
    fn from(pick: RecordedPick) -> Self {
        Self {
            side: side_of(&pick.side),
            start: pick.start,
            end: pick.end,
        }
    }
}

#[test]
fn lays_two_texts_out_as_one_and_copies_a_pick() {
    for case in cases("align-diff-lines") {
        let (original, modified): (String, String) = (case.argument(0), case.argument(1));
        let aligned = align_diff_lines(&original, &modified, &case.argument::<Vec<PickLineChange>>(2));
        let lines: Vec<Value> = aligned
            .iter()
            .map(|line| json!({ "kind": line.kind, "originalLine": line.original_line, "modifiedLine": line.modified_line, "text": line.text }))
            .collect();
        case.assert_returns(&lines);
    }
    for case in cases("build-pick-diff") {
        let (original, modified): (String, String) = (case.argument(0), case.argument(1));
        let changes: Vec<PickLineChange> = case.argument(2);
        let pick = case.argument::<RecordedPick>(3).into();
        case.assert_returns(&build_pick_diff(&original, &modified, &changes, pick));
    }
    for case in cases("pick-label") {
        case.assert_returns(&pick_label(case.argument::<RecordedPick>(0).into()));
    }
}

#[test]
fn finds_the_removed_line_beside_the_pointer() {
    for case in cases("deleted-line") {
        let changes: Vec<PickLineChange> = case.argument(0);
        let from_top = case.argument::<f64>(2) - 100.0;
        let hit = change_of_zone(&changes, case.argument(1)).map(|change| {
            (
                line_in_zone(change, from_top, LINE_HEIGHT),
                change.original_start_line_number,
            )
        });
        case.assert_returns(&hit);
    }
    for case in cases("pick-between") {
        let pick = pick_between(case.argument(0), Side::Modified, case.argument(1));
        case.assert_returns(&(pick.lines.start, pick.lines.end, pick.anchor));
    }
}

type RecordedSide = (Option<usize>, i64, Value);
type RecordedState = (bool, String, bool, bool, bool, bool);

fn side_reads((line_count, scroll_top, visible): RecordedSide) -> SideReads {
    let visible_ranges = match visible {
        Value::String(name) => Err(CaughtError {
            name: (name != "!").then_some(name),
            message: "Illegal value for lineNumber".to_owned(),
            code: None,
            errno: None,
            syscall: None,
            stack: None,
        }),
        visible => {
            let ranges: Vec<(usize, usize)> = serde_json::from_value(visible).unwrap_or_default();
            Ok(ranges
                .iter()
                .map(|(start, end)| LineRange::new(*start, end + 1))
                .collect())
        }
    };
    SideReads {
        line_count: Ok(line_count),
        scroll_top: Ok(scroll_top),
        scroll_height: Ok(27000),
        viewport_height: Ok(528),
        visible_ranges,
    }
}

#[test]
fn says_what_a_viewer_shows_when_it_fails() {
    for case in cases("viewer-snapshot") {
        let reads = ViewerReads {
            line_change_count: Ok(case.argument(0)),
            folded_region_count: Ok(case.argument(1)),
            original: side_reads(case.argument(2)),
            modified: side_reads(case.argument(3)),
        };
        let (is_split, language, hides, pending, in_progress, matches) = case.argument::<RecordedState>(4);
        let state = DiffViewerSnapshotState {
            view_mode: if is_split { "split" } else { "inline" }.to_owned(),
            language,
            hide_unchanged_regions: hides,
            fold_reenable_pending: pending,
            fold_reenable_in_progress: in_progress,
            content_matches: matches,
        };
        case.assert_returns(&snapshot_diff_viewer(&reads, &state));
    }
}

#[test]
fn knows_what_a_scope_and_a_group_stand_for() {
    let scope_of = |name: &str| to_live_scope(serde_json::from_value(json!(name)).ok());
    for case in cases("to-live-scope") {
        let scope = to_live_scope(case.argument::<Option<GitDiffScope>>(0));
        case.assert_returns(&GitDiffScope::from(scope));
    }
    for case in cases("scope-for-group") {
        let scope: LiveChangesScope = scope_of(&case.argument::<String>(0));
        case.assert_returns(&scope_for_group(scope, case.argument::<ChangesFileGroup>(1)));
    }
    for case in cases("staging-paths") {
        let files: Vec<GitDiffFileEntry> = case
            .argument::<Vec<Vec<String>>>(1)
            .into_iter()
            .map(|names| GitDiffFileEntry {
                path: names[0].clone(),
                status: GitDiffStatus::R,
                insertions: 0.into(),
                deletions: 0.into(),
                old_path: names.get(1).cloned(),
                binary: false,
            })
            .collect();
        case.assert_returns(&staging_paths(&case.argument::<Vec<String>>(0), &files));
    }
}

#[test]
fn picks_how_to_compare_and_which_colors() {
    for case in cases("diff-algorithm") {
        let options = select_diff_algorithm_options(case.argument(0), case.argument(1));
        let algorithm = match options.algorithm {
            Algorithm::Advanced => "advanced",
            Algorithm::Legacy => "legacy",
        };
        let returned = match options.max_computation_time {
            Some(limit) => json!({ "diffAlgorithm": algorithm, "maxComputationTime": limit }),
            None => json!({ "diffAlgorithm": algorithm }),
        };
        case.assert_returns(&returned);
    }
    for case in cases("viewer-theme") {
        let name = match viewer_theme(&case.argument::<OrUnknown<ThemeMode>>(0)) {
            Theme::Light => "vs",
            Theme::Dark => "vs-dark",
        };
        case.assert_returns(&name);
    }
}

#[test]
fn marks_a_file_by_what_happened_to_it() {
    let names: [(IconData, &str); 6] = [
        (PLUS, "Plus"),
        (PENCIL, "Pencil"),
        (MINUS, "Minus"),
        (ARROW_RIGHT, "ArrowRight"),
        (COPY, "Copy"),
        (FILE_QUESTION_MARK, "FileQuestionMark"),
    ];
    for case in cases("file-status") {
        let config = file_status_config(case.argument(0));
        let icon = names
            .iter()
            .find(|(icon, _)| *icon == config.icon)
            .map(|(_, name)| *name);
        case.assert_returns(
            &json!({ "icon": icon, "colorClass": config.color_class, "label": config.label.english() }),
        );
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedScope {
    project_path: String,
    base_branch: String,
    worktree_path: Option<String>,
    scope: Option<GitDiffScope>,
    commit_oid: Option<String>,
    range: Option<GitDiffRange>,
}

impl From<RecordedScope> for DiffContentScope {
    fn from(scope: RecordedScope) -> Self {
        Self {
            worktree_path: scope.worktree_path,
            project_path: scope.project_path,
            base_branch: scope.base_branch,
            scope: scope.scope,
            commit_oid: scope.commit_oid,
            range: scope.range,
        }
    }
}

fn weigh(weight: usize) -> DiffContent {
    let side = DiffImageSide::Image {
        size: weight.into(),
        data_url: "x".repeat(weight),
        width: 10.into(),
        height: 20.into(),
    };
    let image = DiffImageContent {
        original: None,
        modified: Some(Shared::new(side)),
        fingerprints: GitFileImageInputKnownFingerprints::default(),
    };
    DiffContent {
        text: empty_diff_text(),
        image: (weight > 0).then_some(image),
    }
}

#[test]
fn compares_and_keeps_what_was_read() {
    for case in cases("diff-scope-key") {
        case.assert_returns(&diff_scope_key(&case.argument::<RecordedScope>(0).into()));
    }
    for case in cases("same-diff-content") {
        case.assert_returns(&is_same_diff_content(&case.argument(0), &case.argument(1)));
    }
    for case in cases("image-bytes") {
        case.assert_returns(&diff_content_image_bytes(&case.argument(0)));
    }
    for case in cases("trim-image-cache") {
        let mut cache: IndexMap<String, DiffContent> = case
            .argument::<Vec<usize>>(0)
            .into_iter()
            .enumerate()
            .map(|(index, weight)| (index.to_string(), weigh(weight)))
            .collect();
        trim_image_cache(&mut cache, case.argument(1));
        case.assert_returns(&cache.keys().collect::<Vec<_>>());
    }
    for case in cases("diff-content-cache") {
        let mut cache = DiffContentCache::with_budget(90);
        let mut after = Vec::new();
        for step in case.argument::<Vec<Vec<Value>>>(0) {
            let key = step[1].as_str().unwrap();
            let found = if step[0] == "get" {
                Some(cache.get(key).is_some())
            } else {
                let weight = step[2].as_u64().unwrap();
                cache.set(key.to_owned(), weigh(usize::try_from(weight).unwrap()));
                None
            };
            after.push(json!([found, cache.keys().collect::<Vec<_>>()]));
        }
        case.assert_returns(&after);
    }
    for case in cases("image-compare-state") {
        let side = |index| case.argument::<Option<DiffImageSide>>(index).map(Shared::new);
        let image = DiffImageContent {
            original: side(0),
            modified: side(1),
            fingerprints: GitFileImageInputKnownFingerprints::default(),
        };
        case.assert_returns(&image_compare_state(&image, case.argument::<ImageCompareMode>(2)));
    }
}

#[test]
fn hands_a_window_what_it_can_draw_at_once() {
    let text = |name: String| match name.as_str() {
        "half" => "x".repeat(CHANGES_FILE_SEED_MAX_CHARS / 2),
        _ => "before\n".to_owned(),
    };
    for case in cases("file-seed") {
        let mut content = weigh(usize::from(case.argument::<bool>(3)));
        content.text.original = text(case.argument(0));
        content.text.modified = text(case.argument(1)) + &case.argument::<String>(2);
        let seed = changes_file_seed_from("src/a.ts", &content).map(|seed| {
            let length = |text: &str| text.encode_utf16().count();
            json!({ "filePath": seed.file_path, "language": seed.language, "lengths": [length(&seed.original), length(&seed.modified)] })
        });
        case.assert_returns(&seed);
    }
    for case in cases("content-from-seed") {
        case.assert_returns(&diff_content_from_seed(
            &case.argument(0),
            &case.argument::<String>(1),
        ));
    }
}

/// What the core answers. A text is a failure.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answers {
    file_content: Option<Value>,
    file_image: Option<Value>,
    open: Option<Value>,
}

fn answer_of<T: serde::de::DeserializeOwned>(answer: Option<Value>) -> Result<T, Failure> {
    match answer {
        Some(Value::String(message)) => Err(Failure {
            name: "Error".to_owned(),
            message,
            code: None,
        }),
        Some(mut answer) => {
            // The recording has the bytes as a list, and a message has them as base64.
            for side in ["original", "modified"] {
                if let Some(bytes) = answer.pointer_mut(&format!("/{side}/bytes")) {
                    let list: Vec<u8> = serde_json::from_value(bytes.take()).unwrap_or_default();
                    *bytes = json!(kangentic_shared_types::Bytes(list));
                }
            }
            serde_json::from_value(answer).map_err(|error| Failure {
                name: "Error".to_owned(),
                message: error.to_string(),
                code: None,
            })
        }
        None => Err(Failure {
            name: "Error".to_owned(),
            message: "nothing was to be asked".to_owned(),
            code: None,
        }),
    }
}

/// Reads a size out of the first two bytes, as the recording's stand-in does.
#[derive(Clone, Default)]
struct FirstBytes(Rc<RefCell<Vec<String>>>);

impl ImageDecoder for FirstBytes {
    fn size_of(&self, data_url: &str) -> LocalBoxFuture<'static, Option<(u32, u32)>> {
        self.0.borrow_mut().push(data_url.to_owned());
        let (_, data) = data_url.split_once(',').unwrap_or_default();
        let bytes: Option<Vec<u32>> = match data {
            "BAUG" => Some(vec![4, 5]),
            "AQID" => Some(vec![1, 2]),
            "AAU=" => Some(vec![0, 5]),
            "BQA=" => Some(vec![5, 0]),
            _ => None,
        };
        let size = bytes.map(|bytes| (bytes[0], bytes[1]));
        async move { size }.boxed_local()
    }
}

fn outside(answers: &Answers) -> (FakeCore, FirstBytes, DiffReads) {
    let core = FakeCore::default();
    let answer = answers.clone();
    core.answer(move |_: git::FileContent| answer_of::<GitFileContentResult>(answer.file_content.clone()));
    let answer = answers.clone();
    core.answer(move |_: git::FileImage| answer_of::<GitImageContentResult>(answer.file_image.clone()));
    let answer = answers.clone();
    core.answer(move |_: pop_out::Open| answer_of::<bool>(answer.open.clone()));
    let images = FirstBytes::default();
    let reads = DiffReads {
        core: Core::new(core.clone()),
        images: Rc::new(images.clone()),
    };
    (core, images, reads)
}

/// What was asked, by the names the recording has.
fn asked(core: &FakeCore) -> Vec<Value> {
    core.asked()
        .into_iter()
        .map(|(name, message)| {
            let name = name.rsplit(':').next().unwrap_or(name);
            let mut row = vec![json!(name)];
            match message.get("input") {
                Some(input) => row.push(input.clone()),
                None => row.extend(
                    message
                        .as_object()
                        .into_iter()
                        .flat_map(|parts| parts.values().cloned()),
                ),
            }
            Value::Array(row)
        })
        .collect()
}

#[test]
fn reads_both_sides_of_a_file() {
    for case in cases("fetch-diff-content") {
        let (core, images, reads) = outside(&case.argument(3));
        let previous: Option<DiffContent> = case.argument(2);
        let fetch = fetch_diff_content(
            &reads,
            case.argument::<GitFileContentInput>(0),
            case.argument(1),
            previous.as_ref(),
        );
        let result = fetch.now_or_never().unwrap();
        let sides = |content: Option<&DiffContent>| {
            let image = content.and_then(|content| content.image.clone());
            image.map_or([None, None], |image| [image.original, image.modified])
        };
        let kept: Vec<bool> = match &result {
            Err(_) => Vec::new(),
            Ok(content) => sides(Some(content))
                .iter()
                .zip(sides(previous.as_ref()))
                .map(|(side, before)| matches!((side, before), (Some(side), Some(before)) if *side == before))
                .collect(),
        };
        let result = match result {
            Ok(content) => json!(content),
            Err(error) => json!(error.message),
        };
        case.assert_returns(
            &json!({ "result": result, "kept": kept, "asked": asked(&core), "decoded": *images.0.borrow() }),
        );
    }
    for case in cases("fetch-document-image") {
        let (core, _, reads) = outside(&case.argument(3));
        let scope = case.argument::<RecordedScope>(0).into();
        let path: String = case.argument(1);
        let side = side_of(&case.argument::<String>(2));
        let result = fetch_document_image(&reads, &scope, &path, side)
            .now_or_never()
            .unwrap();
        let result = match result {
            Ok(url) => json!(url),
            Err(error) => json!({ "failed": error.message }),
        };
        case.assert_returns(&json!({ "result": result, "asked": asked(&core) }));
    }
}

#[test]
fn opens_a_file_in_a_window_or_says_why_not() {
    let params: PopOutChangesFileParams = serde_json::from_value(json!({
        "taskId": "task", "projectId": "project", "filePath": "src/a.ts", "scope": "working", "projectPath": "/project",
        "baseBranch": "main", "status": "M", "binary": false, "taskDisplayId": 7, "taskTitle": "A task",
    }))
    .unwrap();
    let seed = PopOutChangesFileSeed {
        file_path: "src/a.ts".to_owned(),
        original: "before\n".to_owned(),
        modified: "after\n".to_owned(),
        language: "typescript".to_owned(),
    };
    for case in cases("open-file-window") {
        let (core, _, reads) = outside(&case.argument(1));
        let toasts: RefCell<Vec<NewToast>> = RefCell::default();
        let seed = case.argument::<bool>(0).then_some(&seed);
        open_changes_file_window(
            &reads.core,
            |toast| toasts.borrow_mut().push(toast),
            params.clone(),
            seed,
        )
        .now_or_never()
        .unwrap();
        let toasts: Vec<Value> = toasts
            .borrow()
            .iter()
            .map(|toast| {
                let mut shown = json!({ "title": toast.title, "message": toast.message });
                if json!(toast.variant) == "error" {
                    shown["reported"] = json!(toast.reported);
                }
                shown["variant"] = json!(toast.variant);
                shown
            })
            .collect();
        let asked: Vec<Value> = core
            .asked()
            .into_iter()
            .map(|(_, message)| {
                let PopOutParts { params, seed } = parts_of(&message);
                let mut row = vec![json!("open"), json!("changes-file"), params];
                row.extend(seed);
                Value::Array(row)
            })
            .collect();
        case.assert_returns(&json!({ "asked": asked, "toasts": toasts }));
    }
}

struct PopOutParts {
    params: Value,
    seed: Option<Value>,
}

fn parts_of(message: &Value) -> PopOutParts {
    PopOutParts {
        params: message["descriptor"]["params"].clone(),
        seed: message.get("seed").filter(|seed| !seed.is_null()).cloned(),
    }
}

/// The cases of `tests/unit/markdown-preview-highlight.test.ts`.
#[test]
fn finds_the_language_of_a_code_block() {
    let languages: Vec<Language> = serde_json::from_value(json!([
        // Without the check for an empty fence, an empty text would find this one.
        { "id": "plaintext", "aliases": ["", "Plain Text", "text"], "extensions": [".txt"] },
        // An alias goes before an extension, and an id before both.
        { "id": "mdx", "aliases": ["MDX"], "extensions": [".mdx", ".md"] },
        { "id": "markdown", "aliases": ["Markdown", "md"], "extensions": [".markdown"] },
        { "id": "properties", "aliases": ["Properties", "ini"], "extensions": [".properties"] },
        { "id": "ini", "aliases": ["Ini"], "extensions": [".ini"] },
        { "id": "typescript", "aliases": ["TypeScript"], "extensions": [".ts", ".tsx"] },
        { "id": "javascript", "aliases": ["JavaScript", "js"], "extensions": [".js", ".jsx"] },
        { "id": "rust", "aliases": ["Rust"], "extensions": [".rs"] },
        { "id": "bare" },
    ]))
    .unwrap();
    let found = [
        ("typescript", "typescript"),
        ("rust", "rust"),
        ("bare", "bare"),
        ("TypeScript", "typescript"),
        ("js", "javascript"),
        ("Plain Text", "plaintext"),
        ("ts", "typescript"),
        ("tsx", "typescript"),
        ("rs", "rust"),
        ("ini", "ini"),
        ("md", "markdown"),
        ("TYPESCRIPT", "typescript"),
        ("JS", "javascript"),
        ("TSX", "typescript"),
        ("plain text", "plaintext"),
        ("  typescript  ", "typescript"),
        ("\tts\n", "typescript"),
    ];
    for (fence, language) in found {
        assert_eq!(language_for_fence(&languages, fence), Some(language), "{fence:?}");
    }
    for fence in ["cobol", "type script", "", "   ", "\n"] {
        assert_eq!(language_for_fence(&languages, fence), None, "{fence:?}");
    }
    assert_eq!(language_for_fence(&[], "typescript"), None);
}
