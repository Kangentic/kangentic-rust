# kangentic-markdown

Markdown the way the original's packages read it. It stands in for `react-markdown` with `remark-gfm`, `rehype-raw`,
`rehype-slug` and `rehype-sanitize`, for `remove-markdown`, and for `turndown` with `turndown-plugin-gfm`.

- `markdown_nodes(text, id_prefix)` reads Markdown into nodes. HTML in it is a `Node::Raw`.
- `document_nodes(nodes)` makes them a document as GitHub draws it: the safe part of the HTML, ids on headings, alerts.
- `attributes(element, without)` has a node's properties as attributes for dioxus.
- `strip_markdown(text)` is the plain text, and `convert_html_to_markdown(html)` is pasted HTML as Markdown.

The caller draws the nodes, and decides what a link, a picture, an alert's title or colored code is. In the app that is
`markdown_renderer.rs` of `kangentic-ui-common`. This crate has no example page, because the drawing is not in it.

## Tests

`tests/recorded/` compares every entry with the packages at the app's versions. The recorder writes a small random sample. A
longer one:

```
PORT_SAMPLES=10000 node scripts/port-record.mjs crates/libraries/markdown/fixtures/record.ts
cargo test -p kangentic-markdown --test recorded
node scripts/port-record.mjs crates/libraries/markdown/fixtures/record.ts
```

The last command puts the small sample back. With 10,000, 52 of 8,358 texts of random Markdown are read differently, and
the test names them. Most are the differences below, and mixes of them. Of 20,000 random documents one is, and of the
pasted HTML and
the plain texts none.

`node crates/libraries/markdown/fixtures/write-tables.mjs` writes the tables of HTML properties and heading ids again.

## Where it differs

`comrak` reads the Markdown here, and `micromark` there. They differ in texts that people hardly write:

- A list right behind indented code: `3)` begins one here only when it is not the first number.
- A list that begins inside the first line of an item, such as `- - -` with nothing in it.
- An empty item that begins a quote right behind a paragraph: `a`, and `> -` in the next line.
- A definition whose address is empty or HTML: `[n]: <b>`.
- Indented code whose last line is only spaces.
- A web address with a mail address or a bracket inside: `www.a.b@c.example`, `www.a]www.b`, `mailto:a@b@c`.
- A mail address with its protocol behind a bracket that has a backslash: `\[a mailto:b@c.example`.
- An entity for a space right behind an empty box: `- [ ]&#32;`.
- A line of `===` below an item whose text holds a second box or an open bracket.

`markdown-nodes-differ` holds one text for most of these. When one of them agrees, its test fails, and it leaves the list.

Two more are in HTML:

- Parts of a table in a `<template>` in a cell. Nothing in a `<template>` is drawn.
- In pasted HTML a `<thead>` that comes behind other rows. The recorder's parser leaves it there. A browser hands its rows out
  first, and so does this crate.

Markdown more than 200 levels deep is one text, and a document more than 500 elements deep is refused. The original gives up
near 2,000.
