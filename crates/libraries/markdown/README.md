# kangentic-markdown

Markdown the way the original's packages read it. It stands in for `react-markdown` with `remark-gfm`, `rehype-raw`,
`rehype-slug` and `rehype-sanitize`, for `remove-markdown`, and for `turndown` with `turndown-plugin-gfm`.

- `markdown_nodes(text, id_prefix)` reads Markdown into nodes. HTML in it is a `Node::Raw`.
- `document_nodes(nodes)` makes them a document as GitHub draws it: the safe part of the HTML, ids on headings, alerts.
- `attributes(element, without)` has a node's properties as attributes for dioxus.
- `strip_markdown(text)` is the plain text, and `convert_html_to_markdown(html)` is pasted HTML as Markdown.

The caller draws the nodes, and decides what a link, a picture, an alert's title or colored code is. In the app that is
`markdown_renderer.rs` of `kangentic-ui-common`. This crate has no example page, because the drawing is not in it.

- `crates/renderer/components/common/tests/markdown.rs` compares `markdown_nodes` and the attributes with the original,
  together with what draws them.
- `node crates/libraries/markdown/fixtures/write-tables.mjs` writes the tables of HTML properties and heading ids again.
