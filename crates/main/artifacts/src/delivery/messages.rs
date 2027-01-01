//! The messages the Artifacts view sends an agent. An agent reads them, so they are English in every language of
//! the app.

use crate::artifacts::design_roles::DESIGN_GUIDE_TOOL;
use crate::artifacts::outside::WireframeBoard;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_shared_content::artifacts::canvas_manifest::{MAX_CANVAS_BOARDS, board_letter};
use kangentic_shared_content::artifacts::design_guide_block::design_guide_block_lines;
use kangentic_shared_content::artifacts::local_artifacts::latest_version;
use kangentic_shared_domain::js::{round, trim};
use kangentic_shared_types::{
    ArtifactBoardSize, ArtifactNoteInput, ArtifactNoteRect, LocalArtifact, LocalArtifactOriginal,
    LocalArtifactOriginalKind, Number, ViewerVersionRef,
};

const SAVE_TOOL: &str = "kangentic_artifact_save";
const READ_TOOL: &str = "kangentic_artifact_read";

/// In every message that ends in a save.
const STAYS_LOCAL: &str = "It stays in the project, off the web. Do not publish it with the Artifact tool or any other hosting tool unless the owner asks for that.";
/// What a drawn place is measured from, said once when a note drew.
const DRAWN_PLACES: &str = "A drawn place is in the board's pixels, from its top left corner. A drawing can reach past the board's edges, into the canvas around it.";
/// Each step that the agent takes alone costs the owner 2 to 5 seconds.
const IN_ONE_RESPONSE: &str = "Your calls run in the order you send them, so send your edits, the save and the picture that checks them together in one response.";

/// Where a version's files are for the agent, and each board's file, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageFiles {
    pub folder: String,
    pub board_files: Vec<String>,
}

/// An image the owner sent, by the path the agent opens.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageImage {
    pub number: Number,
    pub path: String,
}

/// What a message says of its agent's job, and of how to draw.
#[derive(Debug, Clone, Copy, Default)]
pub struct MessageBrief<'a> {
    pub brief: Option<&'a str>,
    /// The design guide, when the conversation does not have it yet.
    pub guide: Option<&'a str>,
    /// For an Edit: how many boards the Original holds.
    pub original_boards: usize,
    /// For notes: where the version's files are.
    pub files: Option<&'a MessageFiles>,
    /// The one folder a Design agent may draw in, as the agent reads it.
    pub drawing_folder: Option<&'a str>,
    /// The agent runs the calls of one response in order.
    pub calls_run_in_order: bool,
    /// The boards of the version that are drawn as wireframes.
    pub wireframe_boards: &'a [WireframeBoard],
    /// The line that names the project's design kit.
    pub design_kit: Option<&'a str>,
    /// For notes: the task's agent passed on the owner's words.
    pub relayed_by_task_agent: bool,
    /// The id of each note, for a rule made from one. None for notes passed on.
    pub note_ids: &'a [String],
}

/// Text that is there and says something.
fn said(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

fn version_label(version: Option<&ViewerVersionRef>) -> String {
    match version {
        Some(ViewerVersionRef::Original(_)) => "the Original".to_owned(),
        Some(ViewerVersionRef::Number(number)) => format!("v{number}"),
        None => "the newest version".to_owned(),
    }
}

fn rounded(value: Number) -> Number {
    Number::new(round(value.get()))
}

/// `pastEdges(shape, board)`: how far a shape reaches past each edge of its board.
fn past_edges(shape: &ArtifactNoteRect, board: Option<&ArtifactBoardSize>) -> String {
    let Some(board) = board else {
        return String::new();
    };
    let edges = [
        (-shape.x, "left of"),
        (-shape.y, "above"),
        (shape.x + shape.width - board.width, "right of"),
        (shape.y + shape.height - board.height, "below"),
    ];
    let reach: Vec<String> = edges
        .into_iter()
        .map(|(size, side)| (rounded(size), side))
        .filter(|(size, _)| size.get() >= 1.0)
        .map(|(size, side)| format!("{size} px {side}"))
        .collect();
    if reach.is_empty() {
        return String::new();
    }
    format!(" (reaches {} the board)", reach.join(" and "))
}

fn format_shape(shape: &ArtifactNoteRect, board: Option<&ArtifactBoardSize>) -> String {
    let (left, top) = (rounded(shape.x), rounded(shape.y));
    let (right, bottom) = (left + rounded(shape.width), top + rounded(shape.height));
    let past = past_edges(shape, board);
    format!("drawn at x {left} to {right}, y {top} to {bottom}{past}")
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a board's place was checked to be a whole number from 0 on"
)]
fn place_of(board: Number) -> usize {
    board.get() as usize
}

/// `formatNote(note, boardFiles)`: a note as one line, with its number, where it points and what it says.
#[must_use]
pub fn format_note(note: &ArtifactNoteInput, board_files: &[String]) -> String {
    let mut place = Vec::new();
    // It was written on another version than the message names.
    match &note.version {
        Some(ViewerVersionRef::Original(_)) => place.push("on the Original".to_owned()),
        Some(ViewerVersionRef::Number(number)) => place.push(format!("on v{number}")),
        None => {}
    }
    if let Some(board) = note.board.map(place_of) {
        // The files are those of the version the message names.
        let file = note
            .version
            .is_none()
            .then(|| board_files.get(board))
            .flatten();
        let file =
            said(file.map(String::as_str)).map_or_else(String::new, |file| format!(" in {file}"));
        let title = said(note.board_title.as_deref());
        let title = title.map_or_else(String::new, |title| format!(" \"{title}\""));
        place.push(format!("board {}{title}{file}", board_letter(board)));
    }
    let selector = said(note.selector.as_deref());
    if let Some(selector) = selector {
        place.push(match said(note.element_text.as_deref()) {
            Some(text) => format!("element {selector} (\"{text}\")"),
            None => format!("element {selector}"),
        });
    }
    for shape in note.drawn.iter().flatten() {
        place.push(format_shape(shape, note.board_size.as_ref()));
    }
    if let (None, None, Some(area)) = (selector, &note.drawn, &note.rect) {
        place.push(format!(
            "area x {}, y {}, {} by {}",
            rounded(area.x),
            rounded(area.y),
            rounded(area.width),
            rounded(area.height)
        ));
    }
    let place = if place.is_empty() {
        String::new()
    } else {
        format!("[{}] ", place.join(", "))
    };
    format!("{}. {place}{}", note.number, trim(&note.text))
}

fn note_lines(marked: &[&ArtifactNoteInput], board_files: &[String]) -> Vec<String> {
    let mut lines = vec![String::new()];
    if marked
        .iter()
        .flat_map(|note| &note.drawn)
        .any(|drawn| !drawn.is_empty())
    {
        lines.push(DRAWN_PLACES.to_owned());
    }
    lines.extend(marked.iter().map(|note| format_note(note, board_files)));
    lines
}

/// `wireframeLine(boards)`: tells the agent to draw a pick on a wireframe real, whether or not it remembers the
/// guide's line about it.
#[must_use]
pub fn wireframe_line(boards: &[WireframeBoard]) -> Option<String> {
    let named = boards
        .iter()
        .map(|board| format!("{} \"{}\"", board_letter(board.index), board.title));
    let mut named: Vec<String> = named.collect();
    let last = named.pop()?;
    let subject = if named.is_empty() {
        format!("Board {last} is a wireframe")
    } else {
        format!("Boards {} and {last} are wireframes", named.join(", "))
    };
    Some(format!(
        "{subject}. Where a note picks an option on one, draw the pick real in this version, and every board that follows from it, without being asked. Draw a board real by capturing the real screen, never from source code."
    ))
}

fn about_lines(about: &MessageBrief<'_>) -> Vec<String> {
    let kit = said(about.design_kit).map(str::to_owned);
    wireframe_line(about.wireframe_boards)
        .into_iter()
        .chain(kit)
        .collect()
}

fn brief_lines(about: &MessageBrief<'_>) -> Vec<String> {
    let mut lines: Vec<String> = said(about.brief).map(str::to_owned).into_iter().collect();
    lines.extend(
        said(about.guide)
            .into_iter()
            .flat_map(design_guide_block_lines),
    );
    lines
}

/// `buildBriefMessage(message, about)`: what the task's own agent sends its Design agent, after what the Design
/// agent is told of its job.
#[must_use]
pub fn build_brief_message(message: &str, about: &MessageBrief<'_>) -> String {
    let lead = [brief_lines(about), about_lines(about)].concat();
    if lead.is_empty() {
        return message.to_owned();
    }
    format!("{}\n\n{message}", lead.join("\n"))
}

/// One line for each image, by the number its row has in the message box.
fn image_lines(images: &[MessageImage]) -> Vec<String> {
    let opening = match images {
        [] => return Vec::new(),
        [_] => "The owner attached an image:",
        _ => "The owner attached these images:",
    };
    let images = images
        .iter()
        .map(|image| format!("Image {}: @{}", image.number, image.path));
    [opening.to_owned()].into_iter().chain(images).collect()
}

/// The notes of one message: the marked ones, and what the owner typed with no mark.
struct SplitNotes<'notes> {
    marked: Vec<&'notes ArtifactNoteInput>,
    unmarked: Vec<&'notes ArtifactNoteInput>,
    /// Where the unmarked ones stand: `above` or `below` the tag.
    place: &'static str,
}

impl<'notes> SplitNotes<'notes> {
    fn new(notes: &'notes [ArtifactNoteInput]) -> Self {
        let (unmarked, marked): (Vec<_>, Vec<_>) =
            notes.iter().partition(|note| note.board.is_none());
        // A program would run a text that opens like this as a command.
        let is_command = unmarked
            .first()
            .is_some_and(|note| trim(&note.text).starts_with(['/', '!', '#', '&']));
        Self {
            marked,
            unmarked,
            place: if is_command { "below" } else { "above" },
        }
    }

    /// `withOwnersWords(wrapper, split)`: the owner's own words first, as they typed them, because a column can
    /// match a message from its start.
    fn with_owners_words(&self, wrapper: &[String]) -> String {
        let wrapper = wrapper.join("\n");
        if self.unmarked.is_empty() {
            return wrapper;
        }
        let words: Vec<&str> = self.unmarked.iter().map(|note| trim(&note.text)).collect();
        let words = words.join("\n\n");
        if self.place == "above" {
            format!("{words}\n\n{wrapper}")
        } else {
            format!("{wrapper}\n\n{words}")
        }
    }
}

/// `guideRuleLines(notes, place, noteIds)`: the ids that a rule for the design guide needs, and when a note is one.
///
/// It goes with every note, so it says only when. How a rule is written stands in the tool's description
/// (`design_roles.rs`). Both wordings were picked by measurement: `docs/integrations/mcp-server/design-guide-rules.md`.
fn guide_rule_line(
    notes: &[ArtifactNoteInput],
    place: &str,
    note_ids: &[String],
) -> Option<String> {
    if note_ids.is_empty() || note_ids.len() != notes.len() {
        return None;
    }
    let unmarked = notes.iter().filter(|note| note.board.is_none()).count();
    let mut seen = 0;
    let named = notes.iter().zip(note_ids).map(|(note, id)| {
        if note.board.is_some() {
            return format!("note {} is {id}", note.number);
        }
        seen += 1;
        let part = if unmarked > 1 {
            format!(" (part {seen})")
        } else {
            String::new()
        };
        format!("the text {place}{part} is {id}")
    });
    let named: Vec<String> = named.collect();
    Some(format!(
        "Judge each note yourself, and never ask the owner about it. A note about how the canvas is presented (its order, its size, how much detail it holds, how options compare) is a lasting preference even when it is about this canvas: also save it with {DESIGN_GUIDE_TOOL}, rewritten as a general rule. A pick, feedback on the app being designed, and a request for this one design are not. A note that could be about the screens of the app itself is about the app. When unsure, save nothing. Its noteId: {}.",
        named.join(", ")
    ))
}

/// `changeLine(..)`: what to do with the notes, and where the files are, which saves the agent a step.
fn change_line(
    artifact: &LocalArtifact,
    has_marks: bool,
    saves: &str,
    about: &MessageBrief<'_>,
) -> String {
    let change = if has_marks {
        "make the changes"
    } else {
        "make the change"
    };
    let folder = said(about.drawing_folder);
    if let Some(files) = about.files {
        let copy = if has_marks {
            "Copy"
        } else {
            "If it asks for a change, copy"
        };
        let into = folder.map_or_else(String::new, |folder| format!(" into {folder}"));
        let from = &files.folder;
        return format!(
            "Its files are in {from}. {copy} them{into}, {change} in the copy, then {saves}"
        );
    }
    if latest_version(artifact).is_none() && artifact.original.is_none() {
        let within = folder.map_or_else(String::new, |folder| format!(" in {folder}"));
        return format!(
            "It is blank, with no files to read. Draw what is asked for{within}, then {saves}"
        );
    }
    if has_marks {
        format!("Read it with {READ_TOOL} if you need its files, {change}, then {saves}")
    } else {
        format!(
            "If it asks for a change, read the artifact with {READ_TOOL} if you need its files, {change}, then {saves}"
        )
    }
}

fn opening_tag(artifact: &LocalArtifact, version: &str) -> String {
    let name = escape_html(&artifact.name);
    format!(
        "<artifact name=\"{name}\" id=\"{}\" version=\"{version}\">",
        artifact.id
    )
}

const CLOSING_TAG: &str = "</artifact>";

/// Everything the owner sent in one go.
#[derive(Debug, Clone, Copy, Default)]
pub struct OwnersInput<'a> {
    pub notes: &'a [ArtifactNoteInput],
    /// Where the picture of the view is, with each note's mark on it.
    pub capture: Option<&'a str>,
    pub images: &'a [MessageImage],
}

fn who_sent_what(input: &OwnersInput<'_>, split: &SplitNotes<'_>, where_to: &str) -> String {
    let place = split.place;
    if input.notes.is_empty() {
        let images = if input.images.len() == 1 {
            "an image"
        } else {
            "images"
        };
        return format!("The owner sent {images} about {where_to}, with no text.");
    }
    let notes = match split.marked.len() {
        0 => return format!("The owner wrote the text {place} about {where_to}."),
        1 => "a note".to_owned(),
        count => format!("{count} notes"),
    };
    let wrote = if split.unmarked.is_empty() {
        String::new()
    } else {
        format!(", and wrote the text {place}")
    };
    format!("The owner left {notes} on {where_to}{wrote}.")
}

/// `buildNotesMessage(..)`: notes on one version, which ask for the next one.
#[must_use]
pub fn build_notes_message(
    artifact: &LocalArtifact,
    version: Option<&ViewerVersionRef>,
    input: &OwnersInput<'_>,
    about: &MessageBrief<'_>,
) -> String {
    let split = SplitNotes::new(input.notes);
    let SplitNotes {
        marked,
        unmarked,
        place,
    } = &split;
    let where_to = format!(
        "{} of the local artifact \"{}\"",
        version_label(version),
        artifact.name
    );
    let saves = format!(
        "save the result with {SAVE_TOOL}, taskId \"{}\" and artifactId \"{}\", which makes it the next version. Every later save this turn replaces that version, so save as you go. {STAYS_LOCAL}",
        artifact.task_id, artifact.id
    );
    let number = match version {
        Some(ViewerVersionRef::Number(number)) => number.to_string(),
        Some(ViewerVersionRef::Original(_)) => "original".to_owned(),
        None => String::new(),
    };
    let mut lines = vec![opening_tag(artifact, &number)];
    lines.extend(brief_lines(about));
    lines.push(who_sent_what(input, &split, &where_to));
    if about.relayed_by_task_agent && !input.notes.is_empty() {
        let place = if !marked.is_empty() && unmarked.is_empty() {
            "below"
        } else {
            place
        };
        lines.push(format!(
            "The owner's words {place} came from the task's agent, which relayed them about {} of \"{}\".",
            version_label(version),
            artifact.name
        ));
    }
    lines.push(change_line(artifact, !marked.is_empty(), &saves, about));
    if about.calls_run_in_order {
        lines.push(IN_ONE_RESPONSE.to_owned());
    }
    lines.extend(about_lines(about));
    lines.extend(guide_rule_line(input.notes, place, about.note_ids));
    if let (Some(version), Some(newest)) = (version, latest_version(artifact))
        && *version != ViewerVersionRef::Number(newest)
    {
        lines.push(format!(
            "Start from the files of {}, not v{newest}. Your save still becomes the newest version.",
            version_label(Some(version))
        ));
    }
    let mut others: Vec<String> = Vec::new();
    for note in unmarked.iter().filter(|note| note.version.is_some()) {
        let label = version_label(note.version.as_ref());
        if !others.contains(&label) {
            others.push(label);
        }
    }
    if !others.is_empty() {
        lines.push(format!(
            "Some of the text {place} is about {}.",
            others.join(" and ")
        ));
    }
    if let Some(capture) = said(input.capture) {
        lines.push(if marked.is_empty() {
            format!("The view as the owner saw it: @{capture}")
        } else {
            format!("The view with each note's numbered mark: @{capture}")
        });
    }
    lines.extend(image_lines(input.images));
    if !marked.is_empty() {
        let files = about.files.map_or(&[][..], |files| &files.board_files);
        lines.extend(note_lines(marked, files));
    }
    lines.push(CLOSING_TAG.to_owned());
    split.with_owners_words(&lines)
}

/// `buildPublishMessage(..)`: the owner pressed Publish. `calls` are the adapter's, over files that the app wrote,
/// so the agent copies nothing and decides nothing.
#[must_use]
pub fn build_publish_message(
    artifact: &LocalArtifact,
    version: Number,
    calls: &[String],
    brief: Option<&str>,
) -> String {
    let mut lines = vec![opening_tag(artifact, &version.to_string())];
    lines.extend(said(brief).map(str::to_owned));
    lines.push(format!(
        "The owner pressed Publish on v{version} of the local artifact \"{}\". That is their go-ahead to put it on the web, so make the calls below as they are written and ask nothing.",
        artifact.name
    ));
    // An agent doubted each of these once, and then published nothing.
    lines.push(format!(
        "Kangentic has just written the files to upload for v{version}, and cleared what an earlier publish left there. Git ignores their folder, so a file search can say it is empty or missing when it is not."
    ));
    lines.extend_from_slice(calls);
    lines.push(format!(
        "Save no version with {SAVE_TOOL}. If a call fails, try it once more, then say why it failed."
    ));
    lines.push("When it is published, answer with its link and nothing else.".to_owned());
    lines.push(CLOSING_TAG.to_owned());
    lines.join("\n")
}

/// How an agent reads the Original, and what it is.
fn how_to_read(original: Option<&LocalArtifactOriginal>, boards: usize) -> String {
    use LocalArtifactOriginalKind as Kind;
    let Some(original) = original else {
        return "It has no Original.".to_owned();
    };
    let file = original.file.as_deref().unwrap_or_default();
    let kind = original.kind.as_str();
    let url = said(original.url.as_deref());
    // Any kind may have a readable copy, which is the file the agent can open.
    if let Some(readable) = said(original.readable.as_deref()) {
        return format!(
            "Its Original is the file {file} ({kind}), which you cannot read as it is. Read {readable} beside it instead, a readable copy of it, with {READ_TOOL}, version \"original\"."
        );
    }
    match original.kind.known() {
        Some(Kind::Figma) => format!(
            "Its Original is a Figma file: {}. Read it with the Figma tools you have.",
            url.unwrap_or_default()
        ),
        Some(Kind::Image) => format!(
            "Its Original is an image. Read it with {READ_TOOL}, version \"original\". A screen, a document or a diagram in it is rebuilt as HTML. A photo or an illustration stays the picture it is: copy its file into v1. The board is as wide as the image, with nothing around it."
        ),
        Some(Kind::Pdf) => format!(
            "Its Original is a PDF. Read it with {READ_TOOL}, version \"original\". Build v1 as a canvas with one board per page of the PDF, in order, titled \"Page 1\", \"Page 2\" and so on. Each board is the size of its page at 96 pixels an inch (816 by 1056 for Letter, 794 by 1123 for A4), with nothing around the page. A PDF of one page, or of more than {MAX_CANVAS_BOARDS}, is one index.html that wide, its pages one under another."
        ),
        _ if boards > 1 => {
            let from = url.map_or_else(String::new, |url| format!(" saved from {url}"));
            format!(
                "Its Original is a canvas{from}: canvas.json lists its {boards} boards in order, each an HTML file of its own. Read it with {READ_TOOL}, version \"original\", and build v1 as a canvas with the same boards."
            )
        }
        Some(Kind::Web | Kind::Claude) => {
            let from = url.map_or_else(String::new, |url| format!(" ({url})"));
            format!(
                "Its Original is a saved web page{from}. Read it with {READ_TOOL}, version \"original\"."
            )
        }
        _ => format!(
            "Its Original is the file {file} ({kind}). Read it with {READ_TOOL}, version \"original\"."
        ),
    }
}

/// `buildEditMessage(..)`: rebuild the Original as it is, before any change. Notes come along as the first change.
#[must_use]
pub fn build_edit_message(
    artifact: &LocalArtifact,
    input: &OwnersInput<'_>,
    about: &MessageBrief<'_>,
) -> String {
    let split = SplitNotes::new(input.notes);
    let SplitNotes {
        marked,
        unmarked,
        place,
    } = &split;
    let original = artifact.original.as_ref();
    let mut lines = vec![opening_tag(artifact, "original")];
    lines.extend(brief_lines(about));
    lines.push(format!(
        "Build v1 of the local artifact \"{}\" from its Original. {}",
        artifact.name,
        how_to_read(original, about.original_boards)
    ));
    lines.push("Match it first: the same sections in the same order, the same sizes, text and colors, and any option codes it has, such as 2A or 6B, as they are. v1 is the Original rebuilt as HTML, not a redesign.".to_owned());
    // One that is a picture itself has to be drawn in v1.
    let is_picture = original
        .and_then(|original| original.kind.known())
        .is_some_and(|kind| {
            matches!(
                kind,
                LocalArtifactOriginalKind::Image
                    | LocalArtifactOriginalKind::Pdf
                    | LocalArtifactOriginalKind::Figma
            )
        });
    if !is_picture {
        lines.push("Keep every picture in it as the picture it is: copy its file or its data: address into v1. Redraw one as HTML only when a note asks for a change to what it shows.".to_owned());
    }
    lines.push(format!(
        "A page is one index.html. Several screens are a canvas: canvas.json plus one HTML file per board. Save it with {SAVE_TOOL}, taskId \"{}\" and artifactId \"{}\", which makes it v1. Save as you go: the owner watches each save arrive, and every save this turn replaces v1, so the build stays one version. {STAYS_LOCAL}",
        artifact.task_id, artifact.id
    ));
    lines.extend(about_lines(about));
    lines.extend(guide_rule_line(input.notes, place, about.note_ids));
    if !input.notes.is_empty() {
        lines.push(if marked.is_empty() {
            format!("Once it matches, make the changes in the text {place} too.")
        } else if unmarked.is_empty() {
            "Once it matches, make these changes too:".to_owned()
        } else {
            format!("Once it matches, make the changes in the text {place} and these too:")
        });
        if let Some(capture) = said(input.capture) {
            lines.push(if marked.is_empty() {
                format!("The Original as the owner saw it: @{capture}")
            } else {
                format!("The Original with each note's numbered mark: @{capture}")
            });
        }
        lines.extend(image_lines(input.images));
        if !marked.is_empty() {
            lines.extend(note_lines(marked, &[]));
        }
    } else if !input.images.is_empty() {
        let shown = if input.images.len() == 1 {
            "image shows"
        } else {
            "images show"
        };
        lines.push(format!(
            "Once it matches, make what the owner's {shown} too."
        ));
        lines.extend(image_lines(input.images));
    }
    lines.push(CLOSING_TAG.to_owned());
    split.with_owners_words(&lines)
}
