//! What the kit's tool tells the agent.

use jiff::tz::TimeZone;
use kangentic_shared_domain::js::{first_units, parse_date, round};

use super::record::{KitBuild, KitRecord};
use super::{KitChoice, KitWriteResult};
use crate::design_kit::kit_folders::{
    KIT_ASSETS_FOLDER, KIT_FOLDER_FROM_BOARD, KIT_FRAGMENTS_FOLDER, KIT_MARKUP_FOLDER,
    KIT_PAGES_FOLDER, KIT_STYLES_FILE,
};

const READ_BY_SEARCH: &str = "Read these by search, never whole:";

/// Who serves the page a kit was captured from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KitSource {
    /// The app does, for this task, since this time.
    Served { started_at: String },
    /// The app does, for another task.
    OtherTask,
    /// Something else does.
    Origin,
}

fn size_text(bytes: usize) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    #[expect(clippy::cast_precision_loss, reason = "a file is far below 2^53 bytes")]
    let kilobytes = round(bytes as f64 / 1024.0);
    format!("{kilobytes} KB")
}

fn day_of(iso: &str) -> &str {
    first_units(iso, 10)
}

fn minute_of(iso: &str) -> String {
    iso.chars().skip(11).take(5).collect()
}

/// How long ago a time was, in its largest whole unit.
#[must_use]
pub fn age_text(iso: &str, now_ms: i64) -> String {
    let Some(at) = parse_date(iso, &TimeZone::UTC) else {
        return "at a time Kangentic cannot read".to_owned();
    };
    let minutes = (now_ms - at).max(0) / 60_000;
    let (value, unit) = match minutes {
        0 => return "just now".to_owned(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{value} {unit}{} ago", if value == 1 { "" } else { "s" })
}

fn build_text(build: Option<&KitBuild>) -> Option<String> {
    let build = build?;
    let changes = if build.dirty {
        " with uncommitted changes"
    } else {
        ""
    };
    Some(format!(
        "a build of {}{changes}",
        first_units(&build.commit, 7)
    ))
}

/// `, a build of 1234567`, or nothing.
fn after_comma(build: Option<&KitBuild>) -> String {
    build_text(build).map_or_else(String::new, |build| format!(", {build}"))
}

/// The line about a kit in a message to an agent that draws.
#[must_use]
pub fn kit_line(record: &KitRecord) -> String {
    format!(
        "This project has a design kit, captured from {} on {} at {} UTC{}. \
         kangentic_artifact_kit copies it into your drawing folder with or without a page open, and says how old it is. \
         Capture again only when the screen you draw changed since then.",
        record.url,
        day_of(&record.captured_at),
        minute_of(&record.captured_at),
        after_comma(record.build.as_ref()),
    )
}

fn drawing_lines() -> [String; 2] {
    [
        format!(
            "Link {KIT_FOLDER_FROM_BOARD}/{KIT_STYLES_FILE} from each board, and kangentic-canvas.css for the framing. \
             Paths in the markup count from the drawing folder, so a board in a subfolder adds ../ to them."
        ),
        "The markup holds the page's real data. Draw with sample text that reads like the app's own, never names, \
         emails or other data from it."
            .to_owned(),
    ]
}

/// The answer to a capture.
#[must_use]
pub fn kit_answer(
    result: &KitWriteResult,
    drawing_folder: &str,
    source: &KitSource,
    now_ms: i64,
) -> String {
    let record = &result.record;
    let url = &record.url;
    let build = build_text(record.build.as_ref()).unwrap_or_else(|| "a build".to_owned());
    let kind = if record.build.is_some() {
        "build"
    } else {
        "origin"
    };
    let mut lines = vec![match source {
        KitSource::Served { started_at } => format!(
            "Captured {url}, which Kangentic serves from this task's worktree (started {}), {build} (this task's branch), \
             into that build's kit and copied it into {drawing_folder}.",
            age_text(started_at, now_ms)
        ),
        KitSource::OtherTask => format!(
            "Captured {url}, {build} that Kangentic serves for another task, not this task's branch. The capture filed \
             under that build and never touched this task's kit, and was copied into {drawing_folder}."
        ),
        KitSource::Origin => format!(
            "Captured {url} into the kit for its origin and copied it into {drawing_folder}. Kangentic did not serve this \
             page, so it cannot tell which build it came from. Name a serve command in kangentic.json and Kangentic serves \
             this task's worktree for its Design agent."
        ),
    }];
    lines.push(READ_BY_SEARCH.to_owned());
    let styles_path = format!("{KIT_FOLDER_FROM_BOARD}/{KIT_STYLES_FILE}");
    for file in &result.written {
        let screens = record.pages.len();
        let merged = if file.path == styles_path && screens > 1 {
            format!(", merged from {screens} screens of this {kind}")
        } else {
            String::new()
        };
        lines.push(format!(
            "  {} ({}{merged})",
            file.path,
            size_text(file.bytes)
        ));
    }
    lines.push(format!(
        "  {KIT_FOLDER_FROM_BOARD}/{KIT_ASSETS_FOLDER}/ ({} fonts and pictures the stylesheet loads)",
        result.asset_count
    ));
    let pages = result
        .kept_pages
        .iter()
        .map(|slug| format!("{KIT_PAGES_FOLDER}/{slug}.html"));
    let fragments = result
        .kept_fragments
        .iter()
        .map(|name| format!("{KIT_FRAGMENTS_FOLDER}/{name}.html"));
    let kept: Vec<String> = pages.chain(fragments).collect();
    if !kept.is_empty() {
        lines.push(format!(
            "Kept from earlier captures of this {kind}: {}.",
            kept.join(", ")
        ));
    }
    if result.legacy_cleared {
        lines.push(
            "The project's older single kit was removed: kits are now kept per build, so capture each screen you draw again."
                .to_owned(),
        );
    }
    if !result.missed.is_empty() {
        let missed = result
            .missed
            .iter()
            .map(|pick| format!("{} ({})", pick.name, pick.selector));
        let missed: Vec<String> = missed.collect();
        lines.push(format!(
            "Matched nothing on this page: {}.",
            missed.join(", ")
        ));
    }
    lines.extend(drawing_lines());
    lines.join("\n")
}

/// The answer when no page was open, so the saved kit was copied as it is.
#[must_use]
pub fn copied_kit_answer(
    choice: &KitChoice,
    drawing_folder: &str,
    styles_bytes: Option<usize>,
    now_ms: i64,
) -> String {
    let record = &choice.record;
    let captured = &record.captured_at;
    let size = styles_bytes.map_or_else(String::new, |bytes| format!(" ({})", size_text(bytes)));
    let mut lines = vec![
        format!(
            "No page is open in your browser, so nothing was captured. Copied the project's saved kit as it is into \
             {drawing_folder}. {READ_BY_SEARCH}"
        ),
        format!("  {KIT_FOLDER_FROM_BOARD}/{KIT_STYLES_FILE}{size}"),
    ];
    for slug in record.pages.keys() {
        lines.push(format!(
            "  {KIT_MARKUP_FOLDER}/{KIT_PAGES_FOLDER}/{slug}.html"
        ));
    }
    for name in record.fragments.keys() {
        lines.push(format!(
            "  {KIT_MARKUP_FOLDER}/{KIT_FRAGMENTS_FOLDER}/{name}.html"
        ));
    }
    lines.push(format!("  {KIT_FOLDER_FROM_BOARD}/{KIT_ASSETS_FOLDER}/"));
    lines.push(format!(
        "It was captured {} ({} {} UTC) from {}{}. If the screen you draw changed since then, open it in your browser \
         (kangentic_browser_open_pane) and call this again.",
        age_text(captured, now_ms),
        day_of(captured),
        minute_of(captured),
        record.url,
        after_comma(record.build.as_ref()),
    ));
    if !choice.on_branch {
        lines.push(
            "It is not from this task's branch, so its styles may not match what this task changed. Open this task's page in \
             your browser (kangentic_browser_open_pane) and call this again to capture its own build."
                .to_owned(),
        );
    }
    lines.extend(drawing_lines());
    lines.join("\n")
}
