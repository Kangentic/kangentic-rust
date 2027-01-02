# kangentic-terminal-view

A terminal's content and its drawing. It stands in for xterm.js 6.1 with its search, unicode11 and WebGL addons.

- `model` keeps the content, `draw` says what to paint, `find` searches, `links` finds addresses, and `select`, `scroll` and
  `input` do what their names say. None of these touches a page.
- `web`, behind the feature `page`, puts it into a window. Without that feature the core uses the same content.
- **The caller hands in** the output, the size, font and colors, and hears of keys and clicks as an `Event`.
- **The recordings** in `fixtures/` hold what xterm.js answers. Play them with
  `node scripts/port-record.mjs crates/libraries/terminal-view/fixtures/record.ts`.
- **Better than xterm.js** is what `tests/better.rs` holds: links, search, selection and Alt with a click. A recorded case that
  differs because of it is named in `tests/view.rs` or `tests/draw.rs`, with the step where it begins to.
- **Tests in a page** are in `tests/page/`. They play with a real mouse, real keys and fingers on `examples/page.rs` and on
  xterm.js in `examples/original`, which put the same `Shown` on `window.part`. A made-up font of whole pixels gives every
  system the same pictures. `tests/page/page.ts` has it, and what else they share.
- **Example page:** `examples/page.rs` hands a terminal to a page's own script. With the app around it:
  `cargo run -p kangentic-app -- live --pages kangentic-ui-terminal`.
