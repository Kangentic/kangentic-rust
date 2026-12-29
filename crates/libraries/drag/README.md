# kangentic-drag

Dragging by mouse and by keyboard. It stands in for `@dnd-kit/core`, `@dnd-kit/sortable` and `@dnd-kit/utilities`, and is
ported from them (LICENSE-dnd-kit).

It can sort lists, along and across them, find what an item is over by four rules, scroll at an edge, follow the arrow
keys, and draw a copy of the item under the pointer.

- **The screen hands in** what an item looks like, what happens at the end, and a `DragHelp`: the words for a screen
  reader, and whether a person came to an item by keyboard.
- **The recordings** in `fixtures/` hold what `@dnd-kit` answers. Play them with
  `node scripts/port-record.mjs crates/libraries/drag/fixtures/record.ts --check`.
- **The page tests** in `tests/page/` drag with a real mouse and real keys, on the library's page (`examples/original/`) and on ours
  (`examples/pages/`). Both draw the lists of `examples/scenes.json`. `node scripts/port-page-tests.mjs --record drag` asks the
  library, and `node scripts/port-page-tests.mjs drag` compares ours with its answers.
- **A long run** with random cases: `PORT_SAMPLES=20000` before the command that records, without `--check`, then
  `cargo test -p kangentic-drag`. Record again without it afterwards, because only the small sample is committed.
- **With the look of the app:** the board of `cargo run -p kangentic-app -- live --pages kangentic-ui-kit`.

It differs from the library in these, on purpose:

- A drag that ends before the screen has drawn it is told to the screen. The library tells its start alone.
- A key that picks an item up and something that lets go of it in the same task of the browser leave nothing behind. The library
  forgets a listener then, which drops the next item at once.
- A row that rests still (`MoveStyle::RestsStill`) always has `transition: transform 0ms linear`. The library's rows have it only
  after their list was drawn.
- When many items change size in one moment, all of them are measured again. The library loses some, and which ones depends on how
  fast the computer is.
- After a canceled drag the items lose their transition once the slide is over. The library leaves it until the next drawing.

The screens reach it as `kangentic_ui_kit::drag`.
