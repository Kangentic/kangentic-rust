# kangentic-flow-canvas

A canvas of cards with lines between them. It pans, zooms, moves cards, and draws a new line from a port of one card to
another card.

It stands in for React Flow: `@xyflow/react` 13.1.0 and `@xyflow/system` 1.0.2 (MIT, the license is in `src/flow.css`). It has
the part of the library that the Workflows page uses, in the library's own markup and class names. Look there first for
anything that is missing here.

- `Flow` holds the cards and where the canvas is. `FlowCanvas` draws them, and `Handle` is a port of a card.
- `geometry` is the arithmetic with no page. Its recordings ask the library itself.
- A moving card draws its own frame and the lines. The content of a card is drawn again only when its data or its selection
  changes.
- Fixed here are the zoom from 0.5 to 2, the room around the cards when all are shown (6.5 percent), the dots (20 apart, 1.2
  wide) and the panning by wheel. Left out are a box to select with, more than one selected card, deleting, snapping and
  connecting by two clicks.
- What a screen reader hears of a line is the library's English unless the line has a `label`.

## Where it differs from the library

On purpose:

- `fit_view(0.0)` shows all cards at once. The library does it with the next frame.
- `fit_when_measured` shows a new card as soon as it has a size.
- In the middle of a glide the pattern of the dots can differ in the 13th digit.
- `bounds_of` of no card is `None`. The library gives an empty box.
- A wheel zoom holds the place under the pointer as it is at each turn. The library keeps the one it began with until the wheel
  has rested for 150 ms, which shows only when something else moves the canvas in between.
- One line is drawn at a time. In the library a second finger on a port draws a second one.
- The names of the modifier keys count only as a browser writes them. The library takes `shift` for `Shift` too.

As in the library, although it looks wrong:

- A card that could be dragged once keeps the styles of one when it is fixed.
- A card whose drag a second finger stopped keeps the look of a dragged one until its next drag.
- A finger that also holds a card counts for the canvas until all fingers are up.
- A card that a second finger stops goes back to where its last drag left it.

## Tests

- `fixtures/record.ts` asks the library in Node, and `src/played.rs` and `tests/geometry.rs` compare.
  `PORT_SAMPLES=20000` before the recorder makes the random part long. Record again without it afterwards.
- `tests/page` plays with a real mouse, fingers and keys on the library's page and on ours.
- `src/broken.rs` and `tests/broken.rs` hand in broken numbers and names. `PROPTEST_CASES` lengthens them.

## What the caller hands in

- the cards and the lines, each with data of the caller's own type
- `FlowParts`: what draws a card, a line and the line that is being drawn, the names of their types, the color of the dots, and
  the two texts about a card
- how far a pointer goes before it drags, to `Flow::new`
- `FlowEvents`, which also says whether a line may end at a card
- to `reseeded`, whether two cards show the same

See the example page with `cargo run -p kangentic-app -- live --pages kangentic-flow-canvas`. The page `canvas` of
`kangentic-ui-workflows` shows the canvas with 100 tasks.
