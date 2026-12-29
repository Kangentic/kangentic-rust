//! Markdown and HTML as the original's packages read them: `react-markdown` with `remark-gfm` and the `rehype` plugins,
//! `remove-markdown`, and `turndown`.
//!
//! - **[`markdown_nodes`]** reads Markdown into a tree of nodes. HTML in it stays raw.
//! - **[`markdown_document_pipeline`]** makes that a document as GitHub draws it: the safe part of its HTML, ids on
//!   its headings, and [alerts](markdown_alert_kinds).
//! - **[`markdown_attributes`]** has the properties of a node as the attributes React writes for them.
//! - **[`strip_markdown`]** is Markdown as plain text.
//! - **[`markdown_paste_html`]** is pasted HTML as Markdown.
//! - **[`js`]** has the rules of JavaScript's patterns and numbers that all of them rely on.
//!
//! What draws the nodes is with the caller, and so are links, pictures and texts.

mod html_tree;
pub mod js;
pub mod markdown_alert_kinds;
pub mod markdown_attributes;
mod markdown_autolinks;
pub mod markdown_document_pipeline;
mod markdown_marks;
pub mod markdown_nodes;
pub mod markdown_paste_html;
mod markdown_ticks;
pub mod strip_markdown;
