//! What the crate writes in the app's language. The language counts for the whole process, so this has a test
//! program of its own.
#![expect(clippy::unwrap_used, reason = "a test stops at what it cannot read")]

use kangentic_artifacts::originals::claude_canvas::{
    BoardPages, ClaudeBoard, canvas_original_files,
};
use kangentic_artifacts::originals::link::figma_original;
use kangentic_artifacts::store::{ArtifactFileInput, FileContent};
use kangentic_i18n::{Locale, set_language, t};
use kangentic_shared_types::Number;
use url::Url;

fn text_of(files: &[ArtifactFileInput], path: &str) -> String {
    let file = files.iter().find(|file| file.path == path).unwrap();
    let bytes = match &file.content {
        FileContent::Bytes(bytes) => Some(bytes.clone()),
        FileContent::CopyFrom(_) => None,
    };
    String::from_utf8(bytes.unwrap()).unwrap()
}

#[test]
fn a_page_in_the_place_of_a_copy_is_written_in_the_language_of_the_app() {
    set_language(Locale::from_code("de").unwrap());
    let next_step = t!(
        "{playButton} opens the canvas on claude.ai.",
        playButton = t!("Play")
    );
    assert_ne!(next_step, "Play opens the canvas on claude.ai.");

    let boards = ["Main", "Large"].map(|title| ClaudeBoard {
        file: title.to_owned(),
        title: title.to_owned(),
        width: Number::new(800.0),
        height: None,
    });
    let files = canvas_original_files(&boards, &BoardPages::new(), false).unwrap();
    for path in ["index.html", "board-02.html", "board-03.html"] {
        assert!(text_of(&files, path).contains(&next_step));
    }
    // A title claude.ai gave stays as it is. Only the app's own is translated.
    let manifest = text_of(&files, "canvas.json");
    let other_pages = t!("Other pages");
    assert_ne!(other_pages, "Other pages");
    for title in ["Main", "Large", &other_pages] {
        assert!(manifest.contains(&format!("\"title\": \"{title}\"")));
    }

    let original =
        figma_original(&Url::parse("https://www.figma.com/").unwrap(), None, "").unwrap();
    // It becomes the artifact's name, which an agent reads back, so it stays English.
    assert_eq!(original.name, "Figma file");
    let page = text_of(&original.files, "index.html");
    assert!(page.contains(&t!(
        "{editButton} asks the agent to rebuild it from Figma.",
        editButton = t!("Edit")
    )));
}
