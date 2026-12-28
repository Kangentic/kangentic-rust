# kangentic-drag

Dragging by mouse and by keyboard. It stands in for `@dnd-kit/core`, `@dnd-kit/sortable` and `@dnd-kit/utilities`, and is
ported from them (LICENSE-dnd-kit).

It can sort lists, along and across them, find what an item is over by five rules, scroll at an edge, follow the arrow
keys, and draw a copy of the item under the pointer.

- **The screen hands in** what an item looks like, what happens at the end, and a `DragHelp`: the words for a screen
  reader, and whether a person came to an item by keyboard.
- **The recordings** in `fixtures/` hold what `@dnd-kit` answers. Play them with
  `node scripts/port-record.mjs crates/libraries/drag/fixtures/record.ts --check`.
- **Example page:** the board of `cargo run -p kangentic-app -- live --pages kangentic-ui-kit`. It is drawn with the icons and the
  look of the app, so it lies with the kit.

The screens reach it as `kangentic_ui_kit::drag`.
