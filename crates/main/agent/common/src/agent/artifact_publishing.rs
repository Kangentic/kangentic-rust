//! `artifact-publishing.ts`: how an agent's publish tool puts a local artifact on the web.
//!
//! The app writes every file into a folder beside the agent, and the adapter says which calls upload them.

use kangentic_shared_types::LocalArtifactPublishedForm;

/// `PublishFile`: one file of a publish, by its path in the publish folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// An attribute's name and its value.
pub type HtmlAttribute = (String, String);

/// `FlatBoard`: a board as it is drawn, with nothing in it left to run.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatBoard {
    pub title: String,
    pub width: f64,
    pub height: f64,
    /// The `<html>` element's own attributes, in order.
    pub root_attributes: Vec<HtmlAttribute>,
    /// The `<body>` element's.
    pub body_attributes: Vec<HtmlAttribute>,
    /// The root's computed font size, which every `rem` counts in.
    pub root_font_size: String,
    /// The `background` behind the whole board when it is the body's. Missing when the root has its own.
    pub body_background: Option<String>,
    /// Neither the root nor the body has a background, so the board is drawn on white.
    pub plain_white: bool,
    pub css: String,
    pub html: String,
    /// What `css` and `html` name, each by the `./<path>` written there.
    pub files: Vec<PublishFile>,
}

/// `PublishLimits`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishLimits {
    /// The most one file may hold.
    pub file_bytes: u64,
}

/// A file that is in the publish folder already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenFile {
    pub path: String,
    pub bytes: u64,
}

/// The page to update in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviousPublish {
    pub url: String,
    /// What it was last given and this publish no longer holds.
    pub removed_files: Vec<String>,
}

/// `PublishCallsInput`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishCallsInput {
    pub form: LocalArtifactPublishedForm,
    /// The publish folder, relative to where the agent runs.
    pub folder: String,
    pub title: String,
    pub files: Vec<WrittenFile>,
    pub previous: Option<PreviousPublish>,
}

/// `PublishCalls`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishCalls {
    /// What the agent does, as lines of the message.
    pub lines: Vec<String>,
    /// How many results name the link once every upload is in, for the page updated in place.
    pub results_to_update: u32,
    /// The same for a new page.
    pub results_to_create: u32,
}

/// `ArtifactPublishing`: what an adapter whose agent can publish answers.
pub trait ArtifactPublishing: Send + Sync {
    /// The CLI's tool that publishes, whose link the adapter's hooks report.
    fn tool(&self) -> &str;
    fn limits(&self) -> PublishLimits;
    /// Whether the host has a canvas, which is whether the original has `canvasFiles`.
    fn has_canvas(&self) -> bool {
        false
    }
    /// A canvas in the host's own format, or `None` when one of the boards cannot be drawn there.
    fn canvas_files(&self, _title: &str, _boards: &[FlatBoard]) -> Option<Vec<PublishFile>> {
        None
    }
    fn calls(&self, input: &PublishCallsInput) -> PublishCalls;
}

/// `inUploadGroups(files, maxBytes, maxFiles)`: the files in order, in as few groups as keep each under both
/// limits. A file past the byte limit gets a group of its own.
#[must_use]
pub fn in_upload_groups<File>(
    files: Vec<File>,
    size_of: impl Fn(&File) -> u64,
    max_bytes: u64,
    max_files: usize,
) -> Vec<Vec<File>> {
    let mut groups: Vec<Vec<File>> = Vec::new();
    let mut group_bytes = 0;
    for file in files {
        let size = size_of(&file);
        match groups.last_mut() {
            Some(group) if group_bytes + size <= max_bytes && group.len() < max_files => {
                group.push(file);
                group_bytes += size;
            }
            _ => {
                groups.push(vec![file]);
                group_bytes = size;
            }
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn groups_files_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "upload-groups") {
            let sizes: Vec<u64> = case.argument(0);
            let files: Vec<usize> = (0..sizes.len()).collect();
            let groups = in_upload_groups(
                files,
                |index| sizes[*index],
                case.argument(1),
                case.argument(2),
            );
            case.assert_returns(&groups);
        }
    }
}
