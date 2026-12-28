# kangentic-terminal-view

A terminal's content and its drawing. It stands in for xterm.js 6.1 with its search, unicode11 and WebGL addons.

- `model` keeps the content, `draw` says what to paint, `find` searches, `links` finds addresses, and `select`, `scroll` and
  `input` do what their names say. None of these touches a page.
- `web`, behind the feature `page`, puts it into a window. Without that feature the core uses the same content.
- **The caller hands in** the output, the size, font and colors, and hears of keys and clicks as an `Event`.
- **The recordings** in `fixtures/` hold what xterm.js answers. Play them with
  `node scripts/port-record.mjs crates/libraries/terminal-view/fixtures/record.ts`.
- **Example page:** `examples/page.rs` hands a terminal to a page's own script. Its head says how to build it. With the app
  around it: `cargo run -p kangentic-app -- live --pages kangentic-ui-terminal`.
