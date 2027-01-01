//! A canvas as one page: its boards under each other, each in a frame of its own.

use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_shared_domain::js::encode_uri_component;
use kangentic_shared_types::Number;

/// The folder the boards are in, beside the page.
pub const STACKED_BOARDS_FOLDER: &str = "boards";

const STYLES: &str = include_str!("../styles/stacked-page.css");
/// It scales each frame to the page, and takes the height a board reports. The browser that opens a published
/// page runs it, so it stays JavaScript.
const FIT_SCRIPT: &str = include_str!("../scripts/stacked-page-fit.js");

#[derive(Debug, Clone, PartialEq)]
pub struct StackedBoard {
    pub file: String,
    pub title: String,
    pub width: Number,
    pub height: Number,
}

fn section(board: &StackedBoard) -> String {
    let parts: Vec<String> = [STACKED_BOARDS_FOLDER]
        .into_iter()
        .chain(board.file.split('/'))
        .map(encode_uri_component)
        .collect();
    let (source, title, width) = (parts.join("/"), escape_html(&board.title), board.width);
    let height = Number::new(board.height.get().ceil());
    format!(
        "<section><h2>{title}</h2><div class=\"frame\" style=\"width:{width}px;height:{height}px\">\
         <iframe src=\"{source}\" title=\"{title}\" width=\"{width}\" height=\"{height}\" scrolling=\"no\" \
         loading=\"lazy\"></iframe></div></section>\n"
    )
}

#[must_use]
pub fn stacked_page(name: &str, boards: &[StackedBoard]) -> String {
    let sections: String = boards.iter().map(section).collect();
    format!(
        "<!doctype html>\n\
         <html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{}</title>\n\
         <style>{}</style></head><body><main>\n\
         {sections}</main><script>{}</script></body></html>\n",
        escape_html(name),
        STYLES.trim_ascii_end(),
        FIT_SCRIPT.trim_ascii_end(),
    )
}
