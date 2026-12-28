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
  wide) and the panning by wheel. Left out are a box to select with, more than one selected card, deleting and snapping.
- What a screen reader hears of a line is the library's English unless the line has a `label`.

The caller hands in:

- the cards and the lines, each with data of the caller's own type
- `FlowParts`: what draws a card, a line and the line that is being drawn, the names of their types, the color of the dots, and
  the two texts about a card
- how far a pointer goes before it drags, to `Flow::new`
- `FlowEvents`, which also says whether a line may end at a card
- to `reseeded`, whether two cards show the same

See the example page with `cargo run -p kangentic-app -- live --pages kangentic-flow-canvas`. The page `canvas` of
`kangentic-ui-workflows` shows the canvas with 100 tasks.
